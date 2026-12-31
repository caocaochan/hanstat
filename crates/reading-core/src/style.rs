//! Computed styles: the cascade of the book's CSS (and a small user-agent
//! sheet) over each element, for the properties the reader lays out.
//!
//! Lengths are kept in "base units", multiples of the reader's text size, so
//! a book's styled tree does not depend on the size the reader picks: the
//! book's `px` are read against a 16 px default (`16px` is one unit), `em`
//! against the element's font, `%` stays relative to the containing block.
//!
//! Books made for vertical layout (Readmoo, Japanese publishers) set their
//! margins, padding and borders physically for vertical lines; shown
//! horizontally, those are turned a quarter (the right margin, before a
//! vertical-rl block, becomes the top margin), so headings keep their space.

use super::css::Decl;

/// Toolkit-agnostic sRGBA colour (`[r, g, b, a]`, unmultiplied) used across
/// desktop (GPUI), Android, and EPUB CSS cascade without pulling in `ecolor`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color32(pub [u8; 4]);

impl Color32 {
    pub const TRANSPARENT: Self = Self([0, 0, 0, 0]);
    pub const BLACK: Self = Self([0, 0, 0, 255]);
    pub const WHITE: Self = Self([255, 255, 255, 255]);

    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b, 255])
    }

    pub const fn from_rgba_unmultiplied(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self([r, g, b, a])
    }

    pub const fn to_srgba_unmultiplied(self) -> [u8; 4] {
        self.0
    }

    pub const fn r(self) -> u8 {
        self.0[0]
    }

    pub const fn g(self) -> u8 {
        self.0[1]
    }

    pub const fn b(self) -> u8 {
        self.0[2]
    }

    pub const fn a(self) -> u8 {
        self.0[3]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Len {
    #[default]
    Auto,
    /// Multiples of the reader's text size.
    Base(f32),
    /// Of the containing block's width (or the page height, for heights of
    /// replaced elements).
    Pct(f32),
    /// Viewport width percentage (`vw`).
    Vw(f32),
    /// Viewport height percentage (`vh`).
    Vh(f32),
}

impl Len {
    pub fn resolve(self, base_px: f32, of: f32) -> Option<f32> {
        match self {
            Len::Auto => None,
            Len::Base(v) => Some(v * base_px),
            Len::Pct(p) | Len::Vw(p) | Len::Vh(p) => Some(p / 100.0 * of),
        }
    }
    pub fn px(self, base_px: f32, of: f32) -> f32 {
        self.resolve(base_px, of).unwrap_or(0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Family {
    #[default]
    Default,
    Serif,
    Sans,
    /// Kai (楷) or FangSong (仿宋): the calligraphic faces books use for
    /// letters, quotations and epigraphs.
    Kai,
    /// Monospace (`monospace`, `Courier`, `Consolas`, `<code>`, `<pre>`).
    Mono,
    /// Cursive / handwritten / script faces (`cursive`).
    Cursive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextTransform {
    #[default]
    None,
    Uppercase,
    Lowercase,
    Capitalize,
    FullWidth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Display {
    #[default]
    Inline,
    Block,
    ListItem,
    Table,
    TableRowGroup,
    TableRow,
    TableCell,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineBreak {
    #[default]
    Auto,
    Loose,
    Normal,
    Strict,
    Anywhere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextOrientation {
    #[default]
    Mixed,
    Upright,
    Sideways,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RubyPosition {
    #[default]
    Over,
    Under,
    InterCharacter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    Justify,
}

/// CSS `hyphens` (`none`, `manual`, `auto`), CSS Text 4 §6.3.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hyphens {
    None,
    Manual,
    Auto,
}

/// CSS `word-break`, as Korean text reads it: `keep-all` breaks lines only
/// at spaces, `normal` and `break-all` between syllables too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordBreak {
    Normal,
    KeepAll,
    BreakAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WhiteSpace {
    #[default]
    Normal,
    NoWrap,
    Pre,
    PreWrap,
    PreLine,
}

impl WhiteSpace {
    pub fn collapses(self) -> bool {
        matches!(
            self,
            WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine
        )
    }
    pub fn wraps(self) -> bool {
        !matches!(self, WhiteSpace::NoWrap | WhiteSpace::Pre)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VAlign {
    #[default]
    Baseline,
    Super,
    Sub,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Writing {
    #[default]
    Horizontal,
    VerticalRl,
    VerticalLr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineStyle {
    #[default]
    None,
    Solid,
    Dashed,
    Dotted,
    Double,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Border {
    pub width: f32,
    pub style: LineStyle,
    pub color: Option<Color32>,
}

impl Border {
    pub fn visible(&self) -> bool {
        self.style != LineStyle::None && self.width > 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Float {
    #[default]
    None,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ListStyle {
    #[default]
    Disc,
    Circle,
    Square,
    Decimal,
    DecimalLeadingZero,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
    None,
}

/// Sides in CSS order: top, right, bottom, left.
pub type Sides<T> = [T; 4];

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    // Inherited.
    /// Font size in base units.
    pub font: f32,
    pub family: Family,
    pub weight: u16,
    pub italic: bool,
    pub small_caps: bool,
    pub text_transform: TextTransform,
    /// `None`: the theme's text colour.
    pub color: Option<Color32>,
    /// `None`: normal; else a factor of the font size.
    pub line_height: Option<f32>,
    /// A line height given as a length (base units), instead of a factor.
    pub line_height_abs: Option<f32>,
    pub align: Align,
    /// Whether `text-align` was explicitly set by an author rule on this element or an ancestor.
    pub align_explicit: bool,
    /// Optional `text-align-last` / `-epub-text-align-last`.
    pub align_last: Option<Align>,
    pub indent: Option<Len>,
    pub emphasis: Emphasis,
    pub emphasis_color: Option<Color32>,
    /// `None` = language default (`under` for Chinese per CLREQ §5.3.1, `over` for JA/KO);
    /// `Some(true)` = explicit CSS `under`; `Some(false)` = explicit CSS `over`.
    pub emphasis_under: Option<bool>,
    pub emphasis_left: bool,
    /// Base units.
    pub letter_spacing: f32,
    pub white_space: WhiteSpace,
    /// `None`: not set, so the reader picks the default line-breaking mode.
    pub word_break: Option<WordBreak>,
    pub line_break: LineBreak,
    /// CSS `hyphens` (`none`, `manual`, `auto`).
    pub hyphens: Option<Hyphens>,
    pub hidden: bool,
    pub writing: Writing,
    pub text_orientation: TextOrientation,
    pub ruby_position: RubyPosition,
    pub list_style: ListStyle,
    /// `text-combine-upright` (tate-chu-yoko): in vertical text, a short
    /// run of digits or letters set side by side in one character's cell.
    pub combine: bool,
    /// `quotes: none`: suppresses automatic `<q>` quotation marks.
    pub quotes_none: bool,
    // Not inherited (text-decoration propagates to inline descendants).
    pub underline: bool,
    /// `text-decoration-style: wavy` (CLREQ §5.2 书名号甲式).
    pub underline_wavy: bool,
    pub overline: bool,
    pub strike: bool,
    pub display: Display,
    pub margin: Sides<Len>,
    /// True when an author declaration (not UA sheet) set `margin-top` or `margin-bottom`.
    pub margin_top_author: bool,
    pub margin_bottom_author: bool,
    pub padding: Sides<Len>,
    pub border: Sides<Border>,
    pub width: Len,
    pub min_width: Len,
    pub height: Len,
    pub max_width: Len,
    pub max_height: Len,
    pub background: Option<Color32>,
    /// Resolved ZIP path of CSS `background-image: url(...)`.
    pub background_image: Option<String>,
    pub valign: VAlign,
    pub float: Float,
    pub break_before: bool,
    pub break_after: bool,
    pub break_inside_avoid: bool,
    /// `display: inline-block` (or `inline-flex`, `inline-table`): an inline
    /// box with its own background and border. Laid out as such only in a
    /// dictionary popup; in a book it is plain inline text, as before.
    pub inline_block: bool,
    /// `border-radius`, base units.
    pub radius: f32,
    /// `opacity`, multiplied down through the element's descendants (CSS
    /// composites the whole subtree; this fades each part the same).
    pub opacity: f32,
    /// Hint that a monochrome/transparent image should invert on dark themes.
    pub filter_invert: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            font: 1.0,
            family: Family::Default,
            weight: 400,
            italic: false,
            small_caps: false,
            text_transform: TextTransform::None,
            color: None,
            line_height: None,
            line_height_abs: None,
            align: Align::Start,
            align_explicit: false,
            align_last: None,
            indent: None,
            emphasis: Emphasis::None,
            emphasis_color: None,
            emphasis_under: None,
            emphasis_left: false,
            letter_spacing: 0.0,
            white_space: WhiteSpace::Normal,
            word_break: None,
            line_break: LineBreak::Auto,
            hyphens: None,
            hidden: false,
            writing: Writing::Horizontal,
            text_orientation: TextOrientation::Mixed,
            ruby_position: RubyPosition::Over,
            list_style: ListStyle::Disc,
            combine: false,
            quotes_none: false,
            underline: false,
            underline_wavy: false,
            overline: false,
            strike: false,
            display: Display::Inline,
            margin: [Len::Base(0.0); 4],
            margin_top_author: false,
            margin_bottom_author: false,
            padding: [Len::Base(0.0); 4],
            border: [Border::default(); 4],
            width: Len::Auto,
            min_width: Len::Auto,
            height: Len::Auto,
            max_width: Len::Auto,
            max_height: Len::Auto,
            background: None,
            background_image: None,
            valign: VAlign::Baseline,
            float: Float::None,
            break_before: false,
            break_after: false,
            break_inside_avoid: false,
            inline_block: false,
            radius: 0.0,
            opacity: 1.0,
            filter_invert: false,
        }
    }
}

impl Style {
    /// The style a child starts from: inherited properties kept, the rest reset.
    pub fn inherit(&self) -> Style {
        Style {
            font: self.font,
            family: self.family,
            weight: self.weight,
            italic: self.italic,
            small_caps: self.small_caps,
            text_transform: self.text_transform,
            color: self.color,
            line_height: self.line_height,
            line_height_abs: self.line_height_abs,
            align: self.align,
            align_explicit: false,
            align_last: self.align_last,
            indent: self.indent,
            emphasis: self.emphasis.clone(),
            emphasis_color: self.emphasis_color,
            emphasis_under: self.emphasis_under,
            emphasis_left: self.emphasis_left,
            letter_spacing: self.letter_spacing,
            white_space: self.white_space,
            word_break: self.word_break,
            line_break: self.line_break,
            hyphens: self.hyphens,
            hidden: self.hidden,
            writing: self.writing,
            text_orientation: self.text_orientation,
            ruby_position: self.ruby_position,
            list_style: self.list_style,
            combine: self.combine,
            quotes_none: self.quotes_none,
            underline: self.underline,
            underline_wavy: self.underline_wavy,
            overline: self.overline,
            strike: self.strike,
            opacity: self.opacity,
            ..Style::default()
        }
    }
}

/// The user-agent sheet: HTML's default presentation, without the body
/// margin (the reader has its own page margins).
pub const UA_SHEET: &str = r#"
address, article, aside, blockquote, body, center, dd, details, dialog, dir, div, dl, dt,
fieldset, figcaption, figure, footer, form, h1, h2, h3, h4, h5, h6, header, hgroup, hr,
html, legend, main, menu, nav, ol, p, pre, section, summary, ul, caption, svg { display: block }
table { display: table }
thead, tbody, tfoot { display: table-row-group }
tr { display: table-row }
td, th { display: table-cell; padding: 0.15em 0.4em }
colgroup, col { display: none }
li { display: list-item }
head, script, style, title, meta, link, template, rp, noscript { display: none }
p, dl, figure { margin: 1em 0 }
blockquote { margin: 1em 2.5em }
h1 { font-size: 2em; margin: 0.67em 0; font-weight: bold }
h2 { font-size: 1.5em; margin: 0.83em 0; font-weight: bold }
h3 { font-size: 1.17em; margin: 1em 0; font-weight: bold }
h4 { margin: 1.33em 0; font-weight: bold }
h5 { font-size: 0.83em; margin: 1.67em 0; font-weight: bold }
h6 { font-size: 0.67em; margin: 2.33em 0; font-weight: bold }
b, strong, th { font-weight: bold }
i, em, cite, var, dfn, address { font-style: italic }
code, kbd, samp, tt, pre { font-family: monospace }
u, ins { text-decoration: underline }
s, strike, del { text-decoration: line-through }
sup { vertical-align: super; font-size: smaller }
sub { vertical-align: sub; font-size: smaller }
small { font-size: smaller }
big { font-size: larger }
pre { white-space: pre; margin: 1em 0 }
center { text-align: center }
hr { border-top: 1px solid; margin: 0.5em 0 }
ul, ol, menu, dir { margin: 1em 0; padding-left: 2.5em }
ol { list-style-type: decimal }
dd { margin-left: 2.5em }
a[href] { color: #268bd2 }
"#;

/// Apply the declarations matched for an element, in cascade order, to
/// `style` (which starts as the parent's [`Style::inherit`]). `parent` is the
/// parent's computed style, `root_font` the root element's font size (rem).
/// `replaced`: an image, whose width and height are not turned for vertical text.
pub fn apply(style: &mut Style, parent: &Style, root_font: f32, decls: &[&Decl], replaced: bool) {
    let tagged: Vec<(&Decl, bool)> = decls.iter().map(|&d| (d, true)).collect();
    apply_with_origin(style, parent, root_font, &tagged, replaced);
}

/// Like [`apply`], with an `is_author` flag per declaration (`false` for UA
/// sheet rules, `true` for author stylesheets, inline styles, and hints).
pub fn apply_with_origin(
    style: &mut Style,
    parent: &Style,
    root_font: f32,
    decls: &[(&Decl, bool)],
    replaced: bool,
) {
    // Writing mode first: it decides how physical sides are turned.
    for &(d, _) in decls {
        if matches!(
            d.name.as_str(),
            "writing-mode" | "-epub-writing-mode" | "-webkit-writing-mode"
        ) {
            let v = d.value.to_ascii_lowercase();
            style.writing = if v.contains("vertical-rl") || v == "tb-rl" || v == "tb" {
                Writing::VerticalRl
            } else if v.contains("vertical-lr") || v == "tb-lr" {
                Writing::VerticalLr
            } else if v.contains("horizontal") || v == "lr-tb" || v == "lr" {
                Writing::Horizontal
            } else if v == "inherit" {
                parent.writing
            } else {
                style.writing
            };
        }
    }
    // Font size next: em lengths in the other declarations depend on it.
    for &(d, _) in decls {
        if d.name == "font-size" {
            if let Some(f) = font_size(&d.value, parent.font, root_font) {
                style.font = f;
            }
        } else if d.name == "font"
            && let Some(f) = d
                .value
                .split_whitespace()
                .filter(|t| t.parse::<f32>().is_err())
                .find_map(|t| font_size(t.split('/').next().unwrap_or(t), parent.font, root_font))
        {
            style.font = f;
        }
    }
    let em = style.font;
    for &(d, is_author) in decls {
        let name = turn(&d.name, style.writing, replaced);
        set(style, parent, &name, &d.value, em, root_font, is_author);
    }
}

/// The property a physical side or axis maps to when a vertical book is
/// shown horizontally.
fn turn(name: &str, w: Writing, replaced: bool) -> std::borrow::Cow<'_, str> {
    if w == Writing::Horizontal {
        return name.into();
    }
    let side = |s: &str| -> &'static str {
        match (w, s) {
            // vertical-rl: right is the block start (top), left the end
            // (bottom), top the inline start (left), bottom the inline end.
            (Writing::VerticalRl, "right") => "top",
            (Writing::VerticalRl, "left") => "bottom",
            (Writing::VerticalLr, "left") => "top",
            (Writing::VerticalLr, "right") => "bottom",
            (_, "top") => "left",
            (_, "bottom") => "right",
            _ => "top",
        }
    };
    for prefix in ["margin-", "padding-", "border-"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            let (s, tail) = rest.split_once('-').unwrap_or((rest, ""));
            if matches!(s, "top" | "right" | "bottom" | "left") {
                let t = side(s);
                return if tail.is_empty() {
                    format!("{prefix}{t}").into()
                } else {
                    format!("{prefix}{t}-{tail}").into()
                };
            }
        }
    }
    if !replaced {
        let swapped = match name {
            "width" => "height",
            "height" => "width",
            "max-width" => "max-height",
            "max-height" => "max-width",
            _ => return name.into(),
        };
        return swapped.into();
    }
    name.into()
}

/// Four-value shorthands (`margin: a b c d`) turned for vertical books.
fn turn_sides<T: Copy>(v: Sides<T>, w: Writing) -> Sides<T> {
    let [t, r, b, l] = v;
    match w {
        Writing::Horizontal => v,
        // new top = right, right = bottom, bottom = left, left = top
        Writing::VerticalRl => [r, b, l, t],
        // new top = left, bottom = right, left = top, right = bottom
        Writing::VerticalLr => [l, b, r, t],
    }
}

fn side_index(s: &str) -> Option<usize> {
    Some(match s {
        "top" => 0,
        "right" => 1,
        "bottom" => 2,
        "left" => 3,
        _ => return None,
    })
}

fn set(
    style: &mut Style,
    parent: &Style,
    name: &str,
    value: &str,
    em: f32,
    rem: f32,
    is_author: bool,
) {
    let v = value.trim();
    let lower = v.to_ascii_lowercase();
    if lower == "inherit" {
        inherit_one(style, parent, name);
        return;
    }
    let len = |s: &str| length(s, em, rem);
    match name {
        "font-family" => {
            if let Some(f) = family(v) {
                style.family = f;
            }
        }
        "font-weight" => style.weight = font_weight(&lower, parent.weight),
        "font-style" => style.italic = matches!(lower.as_str(), "italic" | "oblique"),
        "font-variant" | "font-variant-caps" => {
            style.small_caps = lower.contains("small-caps");
        }
        "text-transform" | "-epub-text-transform" => {
            style.text_transform = match lower.as_str() {
                "uppercase" => TextTransform::Uppercase,
                "lowercase" => TextTransform::Lowercase,
                "capitalize" => TextTransform::Capitalize,
                "full-width" | "-epub-fullwidth" => TextTransform::FullWidth,
                "none" => TextTransform::None,
                _ => style.text_transform,
            };
        }
        "font" => font_shorthand(style, v, parent.weight),
        "hyphens" | "-webkit-hyphens" | "-epub-hyphens" | "adobe-hyphenate" => {
            style.hyphens = match lower.as_str() {
                "none" => Some(Hyphens::None),
                "manual" => Some(Hyphens::Manual),
                "auto" => Some(Hyphens::Auto),
                _ => style.hyphens,
            };
        }
        "color" => {
            if let Some(c) =
                color_mix(&lower, style.color.or(parent.color)).or_else(|| color(&lower))
            {
                style.color = c;
            }
        }
        "line-height" => line_height(style, &lower, em, rem),
        "text-align" => {
            let parsed = match lower.as_str() {
                "center" | "-webkit-center" => Some(Align::Center),
                "right" | "end" => Some(Align::End),
                "justify" => Some(Align::Justify),
                "left" | "start" => Some(Align::Start),
                _ => None,
            };
            if let Some(a) = parsed {
                style.align = a;
                if is_author {
                    style.align_explicit = true;
                }
            }
        }
        "text-align-last" | "-epub-text-align-last" => {
            style.align_last = match lower.as_str() {
                "center" => Some(Align::Center),
                "right" | "end" => Some(Align::End),
                "justify" => Some(Align::Justify),
                "left" | "start" => Some(Align::Start),
                "auto" => None,
                _ => style.align_last,
            };
        }
        "word-break" | "-epub-word-break" => {
            style.word_break = match lower.as_str() {
                "keep-all" => Some(WordBreak::KeepAll),
                "break-all" => Some(WordBreak::BreakAll),
                "normal" | "break-word" => Some(WordBreak::Normal),
                _ => style.word_break,
            }
        }
        "line-break" | "-epub-line-break" => {
            style.line_break = match lower.as_str() {
                "loose" => LineBreak::Loose,
                "normal" => LineBreak::Normal,
                "strict" => LineBreak::Strict,
                "anywhere" => LineBreak::Anywhere,
                "auto" => LineBreak::Auto,
                _ => style.line_break,
            }
        }
        "text-orientation" | "-epub-text-orientation" | "-webkit-text-orientation" => {
            style.text_orientation = match lower.as_str() {
                "upright" => TextOrientation::Upright,
                "sideways" | "sideways-right" => TextOrientation::Sideways,
                "mixed" => TextOrientation::Mixed,
                _ => style.text_orientation,
            }
        }
        "ruby-position" | "-epub-ruby-position" | "-webkit-ruby-position" => {
            style.ruby_position = match lower.as_str() {
                "under" | "after" | "left" => RubyPosition::Under,
                "inter-character" => RubyPosition::InterCharacter,
                "over" | "before" | "right" => RubyPosition::Over,
                _ => style.ruby_position,
            }
        }
        "quotes" => {
            style.quotes_none = lower == "none";
        }
        "filter" => {
            if lower.contains("invert(") {
                style.filter_invert = true;
            }
        }
        "text-indent" => {
            if lower == "initial" {
                style.indent = Some(Len::Base(0.0));
            } else if lower == "unset" {
                style.indent = parent.indent;
            } else if let Some(l) = len(&lower) {
                style.indent = Some(l);
            }
        }
        "letter-spacing" => {
            style.letter_spacing = match len(&lower) {
                Some(Len::Base(b)) => b,
                _ => 0.0,
            }
        }
        "text-combine-upright"
        | "-webkit-text-combine"
        | "-epub-text-combine"
        | "-epub-text-combine-horizontal" => {
            style.combine = match lower.split_whitespace().next() {
                Some("all" | "horizontal" | "digits") => true,
                Some("none") => false,
                _ => style.combine,
            }
        }
        "white-space" => {
            style.white_space = match lower.as_str() {
                "nowrap" => WhiteSpace::NoWrap,
                "pre" => WhiteSpace::Pre,
                "pre-wrap" | "break-spaces" => WhiteSpace::PreWrap,
                "pre-line" => WhiteSpace::PreLine,
                _ => WhiteSpace::Normal,
            }
        }
        "visibility" => style.hidden = matches!(lower.as_str(), "hidden" | "collapse"),
        "list-style-type" | "list-style" => {
            if lower.contains("none") {
                style.list_style = ListStyle::None;
            } else if lower.contains("decimal-leading-zero") {
                style.list_style = ListStyle::DecimalLeadingZero;
            } else if lower.contains("lower-roman") {
                style.list_style = ListStyle::LowerRoman;
            } else if lower.contains("upper-roman") {
                style.list_style = ListStyle::UpperRoman;
            } else if lower.contains("lower-alpha") || lower.contains("lower-latin") {
                style.list_style = ListStyle::LowerAlpha;
            } else if lower.contains("upper-alpha") || lower.contains("upper-latin") {
                style.list_style = ListStyle::UpperAlpha;
            } else if lower.contains("decimal") || lower.contains("cjk") {
                style.list_style = ListStyle::Decimal;
            } else if lower.contains("circle") {
                style.list_style = ListStyle::Circle;
            } else if lower.contains("square") {
                style.list_style = ListStyle::Square;
            } else if lower.contains("disc") {
                style.list_style = ListStyle::Disc;
            }
        }
        "text-decoration" | "text-decoration-line" => {
            if lower.contains("none") {
                style.underline = false;
                style.underline_wavy = false;
                style.overline = false;
                style.strike = false;
            }
            if lower.contains("underline") {
                style.underline = true;
            }
            if lower.contains("overline") {
                style.overline = true;
            }
            if lower.contains("wavy") {
                style.underline_wavy = true;
            }
            if lower.contains("line-through") {
                style.strike = true;
            }
        }
        "text-decoration-style" => {
            style.underline_wavy = lower.contains("wavy");
        }
        "text-emphasis" | "-webkit-text-emphasis" | "-epub-text-emphasis" => {
            if let Some((mark, color)) = parse_emphasis(v, true) {
                style.emphasis = mark;
                style.emphasis_color = color;
            }
        }
        "text-emphasis-style" | "-webkit-text-emphasis-style" | "-epub-text-emphasis-style" => {
            if let Some((mark, _)) = parse_emphasis(v, false) {
                style.emphasis = mark;
            }
        }
        "text-emphasis-color" | "-webkit-text-emphasis-color" | "-epub-text-emphasis-color" => {
            if let Some(color) = color(v) {
                style.emphasis_color = color;
            }
        }
        "text-emphasis-position"
        | "-webkit-text-emphasis-position"
        | "-epub-text-emphasis-position" => {
            let (mut block, mut side) = (None, None);
            for part in lower.split_ascii_whitespace() {
                match part {
                    "over" | "under" if block.is_none() => block = Some(part == "under"),
                    "right" | "left" if side.is_none() => side = Some(part == "left"),
                    _ => return,
                }
            }
            if let Some(under) = block {
                style.emphasis_under = Some(under);
                style.emphasis_left = side.unwrap_or(false);
            }
        }
        "display" => {
            style.display = match lower.as_str() {
                "none" | "table-column" | "table-column-group" => Display::None,
                "inline" | "inline-block" | "inline-flex" | "inline-table" | "contents"
                | "ruby" | "ruby-base" | "ruby-text" => Display::Inline,
                "list-item" => Display::ListItem,
                "table" => Display::Table,
                "table-row-group" | "table-header-group" | "table-footer-group" => {
                    Display::TableRowGroup
                }
                "table-row" => Display::TableRow,
                "table-cell" => Display::TableCell,
                _ => Display::Block,
            };
            style.inline_block = matches!(
                lower.as_str(),
                "inline-block" | "inline-flex" | "inline-table"
            );
        }
        "border-radius" => {
            if let Some(Len::Base(b)) = lower.split_whitespace().next().and_then(len) {
                style.radius = b.max(0.0);
            } else if lower.trim_end().ends_with('%') {
                // 50% and the like: a pill.
                style.radius = 99.0;
            }
        }
        "opacity" => {
            if let Some(o) = lower
                .strip_suffix('%')
                .and_then(|p| p.trim().parse::<f32>().ok().map(|p| p / 100.0))
                .or_else(|| lower.parse::<f32>().ok())
            {
                style.opacity = parent.opacity * o.clamp(0.0, 1.0);
            }
        }
        "margin" | "padding" => {
            let parts: Vec<Len> = lower.split_whitespace().filter_map(len).collect();
            if let Some(s) = four(&parts) {
                let s = turn_sides(s, style.writing);
                if name == "margin" {
                    style.margin = s;
                    if is_author {
                        style.margin_top_author = true;
                        style.margin_bottom_author = true;
                    }
                } else {
                    style.padding = s;
                }
            }
        }
        "margin-inline" | "padding-inline" => {
            let parts: Vec<Len> = lower.split_whitespace().filter_map(len).collect();
            let pair = match parts.as_slice() {
                [a] => Some((*a, *a)),
                [a, b] => Some((*a, *b)),
                _ => None,
            };
            if let Some((start, end)) = pair {
                let target = if name == "margin-inline" {
                    &mut style.margin
                } else {
                    &mut style.padding
                };
                target[3] = start;
                target[1] = end;
            }
        }
        "margin-block" | "padding-block" => {
            let parts: Vec<Len> = lower.split_whitespace().filter_map(len).collect();
            let pair = match parts.as_slice() {
                [a] => Some((*a, *a)),
                [a, b] => Some((*a, *b)),
                _ => None,
            };
            if let Some((start, end)) = pair {
                if name == "margin-block" {
                    style.margin[0] = start;
                    style.margin[2] = end;
                    if is_author {
                        style.margin_top_author = true;
                        style.margin_bottom_author = true;
                    }
                } else {
                    style.padding[0] = start;
                    style.padding[2] = end;
                }
            }
        }
        "width" => style.width = len(&lower).unwrap_or(Len::Auto),
        "min-width" => style.min_width = len(&lower).unwrap_or(Len::Auto),
        "height" => style.height = len(&lower).unwrap_or(Len::Auto),
        "max-width" => style.max_width = len(&lower).unwrap_or(Len::Auto),
        "max-height" => style.max_height = len(&lower).unwrap_or(Len::Auto),
        "background-image" => {
            if lower == "none" {
                style.background_image = None;
            } else if let Some(url) = extract_url(v) {
                style.background_image = Some(url);
            }
        }
        "background-color" | "background" => {
            if name == "background" {
                if let Some(url) = extract_url(v) {
                    style.background_image = Some(url);
                } else if lower == "none" {
                    style.background_image = None;
                }
            }
            if let Some(c) = color_mix(&lower, style.color) {
                style.background = c;
            } else if let Some(c) = split_ws_top(&lower).into_iter().find_map(color) {
                style.background = c;
            } else if lower.contains("none") {
                style.background = None;
            }
            // `transparent` is no fill, not a box.
            style.background = style.background.filter(|c| c.a() > 0);
        }
        "vertical-align" => {
            style.valign = match lower.as_str() {
                "super" | "sup" | "top" | "text-top" => VAlign::Super,
                "sub" | "bottom" | "text-bottom" => VAlign::Sub,
                "baseline" | "middle" | "center" => VAlign::Baseline,
                _ => match len(&lower) {
                    Some(Len::Base(v)) if v > 0.02 => VAlign::Super,
                    Some(Len::Base(v)) if v < -0.02 => VAlign::Sub,
                    Some(Len::Pct(p)) if p > 5.0 => VAlign::Super,
                    Some(Len::Pct(p)) if p < -5.0 => VAlign::Sub,
                    _ => VAlign::Baseline,
                },
            }
        }
        "float" => {
            style.float = match lower.as_str() {
                "left" => Float::Left,
                "right" => Float::Right,
                _ => Float::None,
            }
        }
        "page-break-before" | "break-before" => {
            style.break_before = matches!(
                lower.as_str(),
                "always" | "page" | "left" | "right" | "recto" | "verso"
            )
        }
        "page-break-after" | "break-after" => {
            style.break_after = matches!(
                lower.as_str(),
                "always" | "page" | "left" | "right" | "recto" | "verso"
            )
        }
        "page-break-inside" | "break-inside" => {
            style.break_inside_avoid = matches!(lower.as_str(), "avoid" | "avoid-page");
        }
        "border" => {
            let b = border(&lower, em, rem, style.color);
            style.border = [b; 4];
        }
        "border-width" | "border-style" | "border-color" => {
            let parts = split_ws_top(&lower);
            let sides = match parts.len() {
                1 => [parts[0]; 4],
                2 => [parts[0], parts[1], parts[0], parts[1]],
                3 => [parts[0], parts[1], parts[2], parts[1]],
                4 => [parts[0], parts[1], parts[2], parts[3]],
                _ => return,
            };
            let sides = turn_sides(sides, style.writing);
            for (i, p) in sides.iter().enumerate() {
                border_part(
                    &mut style.border[i],
                    name.trim_start_matches("border-"),
                    p,
                    em,
                    rem,
                    style.color,
                );
            }
        }
        _ => {
            let parts: Vec<&str> = name.split('-').collect();
            match parts.as_slice() {
                ["margin", s] | ["padding", s] => {
                    if let (Some(i), Some(l)) = (side_index(s), len(&lower)) {
                        if parts[0] == "margin" {
                            style.margin[i] = l;
                            if is_author {
                                if i == 0 {
                                    style.margin_top_author = true;
                                } else if i == 2 {
                                    style.margin_bottom_author = true;
                                }
                            }
                        } else {
                            style.padding[i] = l;
                        }
                    }
                }
                ["margin", "inline", edge] | ["padding", "inline", edge] => {
                    let i = match *edge {
                        "start" => Some(3),
                        "end" => Some(1),
                        _ => None,
                    };
                    if let (Some(i), Some(l)) = (i, len(&lower)) {
                        if parts[0] == "margin" {
                            style.margin[i] = l;
                        } else {
                            style.padding[i] = l;
                        }
                    }
                }
                ["margin", "block", edge] | ["padding", "block", edge] => {
                    let i = match *edge {
                        "start" => Some(0),
                        "end" => Some(2),
                        _ => None,
                    };
                    if let (Some(i), Some(l)) = (i, len(&lower)) {
                        if parts[0] == "margin" {
                            style.margin[i] = l;
                            if is_author {
                                if i == 0 {
                                    style.margin_top_author = true;
                                } else if i == 2 {
                                    style.margin_bottom_author = true;
                                }
                            }
                        } else {
                            style.padding[i] = l;
                        }
                    }
                }
                ["border", "inline", edge] => {
                    let i = match *edge {
                        "start" => Some(3),
                        "end" => Some(1),
                        _ => None,
                    };
                    if let Some(i) = i {
                        style.border[i] = border(&lower, em, rem, style.color);
                    }
                }
                ["border", "block", edge] => {
                    let i = match *edge {
                        "start" => Some(0),
                        "end" => Some(2),
                        _ => None,
                    };
                    if let Some(i) = i {
                        style.border[i] = border(&lower, em, rem, style.color);
                    }
                }
                ["border", s] => {
                    if let Some(i) = side_index(s) {
                        style.border[i] = border(&lower, em, rem, style.color);
                    }
                }
                ["border", s, what] => {
                    if let Some(i) = side_index(s) {
                        border_part(&mut style.border[i], what, &lower, em, rem, style.color);
                    }
                }
                _ => {}
            }
        }
    }
}

fn inherit_one(style: &mut Style, parent: &Style, name: &str) {
    let name = name
        .strip_prefix("-webkit-")
        .or_else(|| name.strip_prefix("-epub-"))
        .unwrap_or(name);
    match name {
        "color" => style.color = parent.color,
        "font-weight" => style.weight = parent.weight,
        "font-style" => style.italic = parent.italic,
        "font-variant" | "font-variant-caps" => style.small_caps = parent.small_caps,
        "hyphens" | "-webkit-hyphens" | "-epub-hyphens" => style.hyphens = parent.hyphens,
        "text-transform" => style.text_transform = parent.text_transform,
        "font-family" => style.family = parent.family,
        "text-align" => {
            style.align = parent.align;
            style.align_explicit = parent.align_explicit;
        }
        "text-indent" => style.indent = parent.indent,
        "text-emphasis" => {
            style.emphasis = parent.emphasis.clone();
            style.emphasis_color = parent.emphasis_color;
        }
        "text-emphasis-style" => style.emphasis = parent.emphasis.clone(),
        "text-emphasis-color" => style.emphasis_color = parent.emphasis_color,
        "text-emphasis-position" => {
            style.emphasis_under = parent.emphasis_under;
            style.emphasis_left = parent.emphasis_left;
        }
        "word-break" => style.word_break = parent.word_break,
        "line-height" => {
            style.line_height = parent.line_height;
            style.line_height_abs = parent.line_height_abs;
        }
        "margin" => style.margin = parent.margin,
        "padding" => style.padding = parent.padding,
        _ => {}
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Emphasis {
    #[default]
    None,
    Auto(bool),
    Mark(&'static str),
    Custom(std::sync::Arc<str>),
}

impl Emphasis {
    /// Default glyph for this emphasis style.
    ///
    /// In vertical mode, Japanese/Korean `Auto` uses sesame (`﹅`/`﹆`, JLREQ §3.3.9),
    /// while Chinese `Auto` uses round dots (`●`/`○`, CLREQ §5.3.1, App. A.4).
    pub fn mark_for(&self, vertical: bool, chinese: bool) -> &str {
        match self {
            Self::None => "",
            Self::Auto(false) if vertical && !chinese => "﹅",
            Self::Auto(true) if vertical && !chinese => "﹆",
            Self::Auto(false) => "●",
            Self::Auto(true) => "○",
            Self::Mark(mark) => mark,
            Self::Custom(mark) => mark,
        }
    }

    pub fn mark(&self, vertical: bool) -> &str {
        self.mark_for(vertical, false)
    }
}

fn parse_emphasis(v: &str, shorthand: bool) -> Option<(Emphasis, Option<Color32>)> {
    use unicode_segmentation::UnicodeSegmentation;
    let (mut fill, mut shape, mut mark, mut ink) = (None, None, None, None);
    for token in split_ws_top(v) {
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "filled" | "open" if fill.is_none() => fill = Some(lower == "open"),
            "dot" | "circle" | "double-circle" | "triangle" | "sesame" if shape.is_none() => {
                shape = Some(match lower.as_str() {
                    "dot" => ["•", "◦"],
                    "circle" => ["●", "○"],
                    "double-circle" => ["◉", "◎"],
                    "triangle" => ["▲", "△"],
                    _ => ["﹅", "﹆"],
                });
            }
            "none" if mark.is_none() => mark = Some(Emphasis::None),
            _ if mark.is_none()
                && token.len() >= 2
                && matches!(token.as_bytes()[0], b'\'' | b'"')
                && token.as_bytes()[0] == token.as_bytes()[token.len() - 1] =>
            {
                mark = Some(Emphasis::Custom(
                    token[1..token.len() - 1]
                        .graphemes(true)
                        .next()
                        .unwrap_or("")
                        .into(),
                ));
            }
            _ if shorthand && ink.is_none() => ink = Some(color(token)?),
            _ => return None,
        }
    }
    if mark.is_some() && (shape.is_some() || fill.is_some()) {
        return None;
    }
    let mark = mark.or_else(|| {
        shape
            .map(|s| Emphasis::Mark(s[usize::from(fill.unwrap_or(false))]))
            .or_else(|| fill.map(Emphasis::Auto))
    });
    if mark.is_none() && ink.is_none() {
        return None;
    }
    Some((mark.unwrap_or_default(), ink.flatten()))
}

fn four<T: Copy>(p: &[T]) -> Option<Sides<T>> {
    Some(match p.len() {
        1 => [p[0]; 4],
        2 => [p[0], p[1], p[0], p[1]],
        3 => [p[0], p[1], p[2], p[1]],
        4 => [p[0], p[1], p[2], p[3]],
        _ => return None,
    })
}

/// Split at ASCII whitespace outside parentheses (so `rgb(...)` and
/// `color-mix(...)` stay one token).
fn split_ws_top(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    for (i, c) in s.char_indices() {
        match c {
            '(' => {
                start.get_or_insert(i);
                depth += 1;
            }
            ')' => {
                depth = (depth - 1).max(0);
            }
            c if c.is_ascii_whitespace() && depth == 0 => {
                if let Some(a) = start.take() {
                    out.push(&s[a..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(a) = start {
        out.push(&s[a..]);
    }
    out
}

fn border(v: &str, em: f32, rem: f32, current: Option<Color32>) -> Border {
    let mut b = Border {
        width: 1.0 / 16.0 * 3.0,
        style: LineStyle::None,
        color: None,
    };
    for t in split_ws_top(v) {
        border_part(&mut b, "style", t, em, rem, current);
        border_part(&mut b, "width", t, em, rem, current);
        border_part(&mut b, "color", t, em, rem, current);
    }
    b
}

fn border_part(b: &mut Border, what: &str, t: &str, em: f32, rem: f32, current: Option<Color32>) {
    match what {
        "style" => {
            let s = match t {
                "solid" | "groove" | "ridge" | "inset" | "outset" => Some(LineStyle::Solid),
                "dashed" => Some(LineStyle::Dashed),
                "dotted" => Some(LineStyle::Dotted),
                "double" => Some(LineStyle::Double),
                "none" | "hidden" => Some(LineStyle::None),
                _ => None,
            };
            if let Some(s) = s {
                b.style = s;
            }
        }
        "width" => {
            let w = match t {
                "thin" => Some(1.0 / 16.0),
                "medium" => Some(3.0 / 16.0),
                "thick" => Some(5.0 / 16.0),
                _ => match length(t, em, rem) {
                    Some(Len::Base(v)) => Some(v),
                    _ => None,
                },
            };
            if let Some(w) = w {
                b.width = w;
            }
        }
        "color" => {
            if let Some(c) = color_mix(t, current).or_else(|| color(t)) {
                b.color = c;
            }
        }
        _ => {}
    }
}

fn font_weight(v: &str, parent: u16) -> u16 {
    match v {
        "normal" => 400,
        "bold" => 700,
        "bolder" => match parent {
            1..=349 => 400,
            350..=549 => 700,
            _ => parent.max(900),
        },
        "lighter" => match parent {
            1..=549 => parent.min(100),
            550..=749 => 400,
            _ => 700,
        },
        _ => v
            .parse::<f32>()
            .ok()
            .filter(|n| (1.0..=1000.0).contains(n))
            .map_or(parent, |n| n.round() as u16),
    }
}

fn font_shorthand(style: &mut Style, v: &str, parent: u16) {
    let lower = v.to_ascii_lowercase();
    let mut tokens = lower.split_whitespace().peekable();
    style.weight = 400;
    style.italic = false;
    style.small_caps = false;
    while let Some(t) = tokens.peek() {
        match *t {
            "italic" | "oblique" => style.italic = true,
            "small-caps" => style.small_caps = true,
            "normal" => {}
            "bold" | "bolder" | "lighter" => style.weight = font_weight(t, parent),
            _ if t.parse::<f32>().is_ok() => style.weight = font_weight(t, parent),
            _ => break,
        }
        tokens.next();
    }
    // Size[/line-height], then the families (font size itself is set earlier).
    if let Some(size) = tokens.next()
        && let Some((_, lh)) = size.split_once('/')
    {
        line_height(style, lh, style.font, style.font);
    }
    let rest: Vec<&str> = tokens.collect();
    if let Some(f) = family(&rest.join(" ")) {
        style.family = f;
    }
}

fn line_height(style: &mut Style, v: &str, em: f32, rem: f32) {
    if v == "normal" {
        style.line_height = None;
        style.line_height_abs = None;
    } else if let Ok(n) = v.parse::<f32>() {
        style.line_height = Some(n);
        style.line_height_abs = None;
    } else if let Some(p) = v
        .strip_suffix('%')
        .and_then(|n| n.trim().parse::<f32>().ok())
    {
        style.line_height = Some(p / 100.0);
        style.line_height_abs = None;
    } else if let Some(n) = v
        .strip_suffix("em")
        .filter(|_| !v.ends_with("rem"))
        .and_then(|n| n.trim().parse::<f32>().ok())
    {
        style.line_height = Some(n);
        style.line_height_abs = None;
    } else if let Some(Len::Base(b)) = length(v, em, rem) {
        style.line_height_abs = Some(b);
        style.line_height = None;
    }
}

/// Extract a resolved URL from `url("...")` inside a CSS declaration value.
fn extract_url(v: &str) -> Option<String> {
    let lower = v.to_ascii_lowercase();
    let idx = lower.find("url(")?;
    let rest = &v[idx + 4..];
    let end = rest.find(')')?;
    let raw = rest[..end].trim().trim_matches(['"', '\'']).trim();
    if raw.is_empty() || raw.starts_with("data:") || raw.contains("://") {
        return None;
    }
    Some(raw.to_owned())
}

/// The generic family a `font-family` list asks for, from its first
/// recognisable name.
fn family(v: &str) -> Option<Family> {
    for name in v.split(',') {
        let n = name.trim().trim_matches(['"', '\'']).to_lowercase();
        if n.is_empty() {
            continue;
        }
        const MONO: &[&str] = &[
            "monospace",
            "monospaced",
            "courier",
            "consolas",
            "menlo",
            "monaco",
            "typewriter",
            "inconsolata",
            "fira code",
            "jetbrains mono",
            "source code",
            "dejavu sans mono",
            "liberation mono",
            "lucide console",
            "andale mono",
        ];
        if MONO.iter().any(|k| n.contains(k)) {
            return Some(Family::Mono);
        }
        if n.starts_with("sans-serif") {
            return Some(Family::Sans);
        }
        // Before the others: "STKaiti", "FangSong" would match "song".
        const KAI: &[&str] = &["kai", "楷", "fangsong", "仿宋", "fang song"];
        if KAI.iter().any(|k| n.contains(k)) {
            return Some(Family::Kai);
        }
        const CURSIVE: &[&str] = &["cursive", "script", "handwrit", "snell", "zapfino", "brush"];
        if CURSIVE.iter().any(|k| n.contains(k)) {
            return Some(Family::Cursive);
        }
        const SANS: &[&str] = &[
            "sans",
            "gothic",
            "hei",
            "黑",
            "ゴシック",
            "yuan",
            "圆",
            "圓",
            "pingfang",
            "yahei",
            "jhenghei",
            "arial",
            "helvetica",
            "verdana",
            "dengxian",
            "等线",
        ];
        const SERIF: &[&str] = &[
            "serif", "ming", "明", "song", "宋", "mincho", "times", "georgia", "fantasy",
        ];
        if SANS.iter().any(|k| n.contains(k)) {
            return Some(Family::Sans);
        }
        if SERIF.iter().any(|k| n.contains(k)) {
            return Some(Family::Serif);
        }
    }
    None
}

/// A font size in base units.
fn font_size(v: &str, parent: f32, root: f32) -> Option<f32> {
    let v = v.trim().to_ascii_lowercase();
    let k = match v.as_str() {
        "xx-small" => 9.0 / 16.0,
        "x-small" => 10.0 / 16.0,
        "small" => 13.0 / 16.0,
        "medium" => 1.0,
        "large" => 18.0 / 16.0,
        "x-large" => 24.0 / 16.0,
        "xx-large" => 2.0,
        "xxx-large" => 3.0,
        "smaller" => return Some(parent / 1.2),
        "larger" => return Some(parent * 1.2),
        _ => {
            return match length(&v, parent, root)? {
                Len::Base(b) => Some(b.clamp(0.3, 6.0)),
                Len::Pct(p) => Some((parent * p / 100.0).clamp(0.3, 6.0)),
                Len::Vw(p) | Len::Vh(p) => Some((p / 4.0).clamp(0.5, 4.0)),
                Len::Auto => None,
            };
        }
    };
    Some(k)
}

/// The links' colour in [`UA_SHEET`]; drawn in the theme's link colour.
pub const UA_LINK: Color32 = Color32::from_rgb(0x26, 0x8b, 0xd2);

/// A CSS length; `em` and `rem` are the element's and the root's font size.
/// The ink `currentColor` means where a style leaves the colour to the theme.
const THEME_INK: Color32 = Color32::from_rgb(0x1f, 0x3c, 0x46);

/// `color-mix(in srgb, <a> N%, <b>)` with `transparent` as one side (what
/// dictionaries use to tint with the text colour): `<a>` at N% opacity.
/// `current` is the element's colour (`None`: the theme's).
fn color_mix(v: &str, current: Option<Color32>) -> Option<Option<Color32>> {
    let inner = v.trim().strip_prefix("color-mix(")?.strip_suffix(')')?;
    let parts = super::css::split_top(inner, ',');
    if parts.len() != 3 || !parts[0].contains("srgb") {
        return None;
    }
    let side = |s: &str| -> Option<(Option<Color32>, Option<f32>)> {
        let mut c = None;
        let mut pct = None;
        for t in s.split_whitespace() {
            if let Some(p) = t.strip_suffix('%') {
                pct = p.parse::<f32>().ok().map(|p| p / 100.0);
            } else if t == "currentcolor" {
                c = Some(Some(current.unwrap_or(THEME_INK)));
            } else if t == "transparent" {
                c = Some(None);
            } else {
                c = color(t);
            }
        }
        Some((c?, pct))
    };
    let (a, pa) = side(parts[1])?;
    let (b, pb) = side(parts[2])?;
    match (a, b) {
        (Some(c), None) => {
            let share = pa.or(pb.map(|p| 1.0 - p)).unwrap_or(0.5).clamp(0.0, 1.0);
            let [r, g, b, a] = c.to_srgba_unmultiplied();
            Some(Some(Color32::from_rgba_unmultiplied(
                r,
                g,
                b,
                (a as f32 * share).round() as u8,
            )))
        }
        (None, Some(c)) => {
            let share = pb.or(pa.map(|p| 1.0 - p)).unwrap_or(0.5).clamp(0.0, 1.0);
            let [r, g, b, a] = c.to_srgba_unmultiplied();
            Some(Some(Color32::from_rgba_unmultiplied(
                r,
                g,
                b,
                (a as f32 * share).round() as u8,
            )))
        }
        (Some(ca), Some(cb)) => {
            let (wa, wb) = match (pa, pb) {
                (Some(p1), Some(p2)) => {
                    let sum = (p1 + p2).max(1e-6);
                    (p1 / sum, p2 / sum)
                }
                (Some(p1), None) => (p1.clamp(0.0, 1.0), 1.0 - p1.clamp(0.0, 1.0)),
                (None, Some(p2)) => (1.0 - p2.clamp(0.0, 1.0), p2.clamp(0.0, 1.0)),
                (None, None) => (0.5, 0.5),
            };
            let [ar, ag, ab, aa] = ca.to_srgba_unmultiplied();
            let [br, bg, bb, ba] = cb.to_srgba_unmultiplied();
            let mix =
                |x: u8, y: u8| (x as f32 * wa + y as f32 * wb).round().clamp(0.0, 255.0) as u8;
            Some(Some(Color32::from_rgba_unmultiplied(
                mix(ar, br),
                mix(ag, bg),
                mix(ab, bb),
                mix(aa, ba),
            )))
        }
        (None, None) => Some(Some(Color32::TRANSPARENT)),
    }
}

fn length(v: &str, em: f32, rem: f32) -> Option<Len> {
    let v = v.trim();
    if v == "auto" {
        return Some(Len::Auto);
    }
    if v == "0" {
        return Some(Len::Base(0.0));
    }
    let num_end = v
        .char_indices()
        .find(|(_, c)| !(c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+'))
        .map_or(v.len(), |(i, _)| i);
    let n: f32 = v[..num_end].parse().ok()?;
    let unit = &v[num_end..];
    Some(match unit {
        "px" => Len::Base(n / 16.0),
        "pt" => Len::Base(n * 4.0 / 3.0 / 16.0),
        "pc" => Len::Base(n),
        "in" => Len::Base(n * 6.0),
        "cm" => Len::Base(n * 96.0 / 2.54 / 16.0),
        "mm" => Len::Base(n * 96.0 / 25.4 / 16.0),
        "q" => Len::Base(n * 96.0 / 101.6 / 16.0),
        "em" => Len::Base(n * em),
        "rem" => Len::Base(n * rem),
        "ex" | "ch" => Len::Base(n * em * 0.5),
        "%" => Len::Pct(n),
        "vw" | "vmin" | "vmax" => Len::Vw(n),
        "vh" => Len::Vh(n),
        "" => Len::Base(n / 16.0),
        _ => return None,
    })
}

/// A colour; `Some(None)` is "the default text colour" (currentColor, black).
fn color(v: &str) -> Option<Option<Color32>> {
    let v = v.trim();
    if let Some(hex) = v.strip_prefix('#') {
        let h = |s: &str| u8::from_str_radix(s, 16).ok();
        let (r, g, b, a) = match hex.len() {
            3 | 4 => {
                let d: Vec<u8> = hex
                    .chars()
                    .filter_map(|c| h(&c.to_string()))
                    .map(|x| x * 17)
                    .collect();
                (
                    d.first()?.to_owned(),
                    *d.get(1)?,
                    *d.get(2)?,
                    d.get(3).copied().unwrap_or(255),
                )
            }
            6 | 8 => (
                h(&hex[0..2])?,
                h(&hex[2..4])?,
                h(&hex[4..6])?,
                hex.get(6..8).and_then(h).unwrap_or(255),
            ),
            _ => return None,
        };
        return Some(Some(Color32::from_rgba_unmultiplied(r, g, b, a)));
    }
    if let Some(args) = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb(")) {
        let args = args.trim_end_matches(')');
        let parts: Vec<f32> = args
            .split([',', ' ', '/'])
            .filter(|s| !s.is_empty())
            .filter_map(|s| {
                let s = s.trim();
                if let Some(p) = s.strip_suffix('%') {
                    p.parse::<f32>().ok().map(|x| x * 2.55)
                } else {
                    s.parse::<f32>().ok()
                }
            })
            .collect();
        if parts.len() < 3 {
            return None;
        }
        let a = parts
            .get(3)
            .map_or(255.0, |a| if *a <= 1.0 { a * 255.0 } else { *a });
        return Some(Some(Color32::from_rgba_unmultiplied(
            parts[0] as u8,
            parts[1] as u8,
            parts[2] as u8,
            a as u8,
        )));
    }
    let named = match v {
        "currentcolor" | "initial" | "unset" => return Some(None),
        "transparent" => Color32::TRANSPARENT,
        "black" => Color32::BLACK,
        "white" => Color32::WHITE,
        "gray" | "grey" => Color32::from_rgb(128, 128, 128),
        "silver" => Color32::from_rgb(192, 192, 192),
        "dimgray" | "dimgrey" => Color32::from_rgb(105, 105, 105),
        "darkgray" | "darkgrey" => Color32::from_rgb(169, 169, 169),
        "lightgray" | "lightgrey" => Color32::from_rgb(211, 211, 211),
        "red" => Color32::from_rgb(255, 0, 0),
        "darkred" | "maroon" => Color32::from_rgb(128, 0, 0),
        "green" => Color32::from_rgb(0, 128, 0),
        "blue" => Color32::from_rgb(0, 0, 255),
        "navy" => Color32::from_rgb(0, 0, 128),
        "purple" => Color32::from_rgb(128, 0, 128),
        "teal" => Color32::from_rgb(0, 128, 128),
        "olive" => Color32::from_rgb(128, 128, 0),
        "orange" => Color32::from_rgb(255, 165, 0),
        "brown" => Color32::from_rgb(165, 42, 42),
        _ => return None,
    };
    Some(Some(named))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl(n: &str, v: &str) -> Decl {
        Decl {
            name: n.into(),
            value: v.into(),
            important: false,
        }
    }

    #[test]
    fn numeric_weights_survive_shorthand_and_inheritance() {
        let parent = Style::default();
        let mut s = parent.inherit();
        apply(
            &mut s,
            &parent,
            1.0,
            &[&decl("font", "italic 450 20px/1.5 serif")],
            false,
        );
        assert_eq!((s.weight, s.font, s.italic), (450, 1.25, true));
        assert_eq!(s.inherit().weight, 450);
        assert_eq!(font_weight("bolder", 450), 700);
        assert_eq!(font_weight("lighter", 700), 400);
        assert_eq!(font_weight("850", 400), 850);
    }

    #[test]
    fn lengths_and_sizes() {
        assert_eq!(length("16px", 1.0, 1.0), Some(Len::Base(1.0)));
        assert_eq!(length("2em", 1.5, 1.0), Some(Len::Base(3.0)));
        assert_eq!(length("50%", 1.0, 1.0), Some(Len::Pct(50.0)));
        assert_eq!(font_size("x-large", 1.0, 1.0), Some(1.5));
        assert_eq!(font_size("120%", 1.0, 1.0), Some(1.2));
    }

    #[test]
    fn vertical_book_turns_sides() {
        let parent = Style::default();
        let mut s = parent.inherit();
        let d = [
            decl("-epub-writing-mode", "vertical-rl"),
            decl("margin-right", "2em"),
            decl("margin-top", "1em"),
            decl("padding", "1px 2px 3px 4px"),
        ];
        let refs: Vec<&Decl> = d.iter().collect();
        apply(&mut s, &parent, 1.0, &refs, false);
        assert_eq!(s.writing, Writing::VerticalRl);
        assert_eq!(s.margin[0], Len::Base(2.0)); // right → top
        assert_eq!(s.margin[3], Len::Base(1.0)); // top → left
        assert_eq!(
            s.padding,
            [
                Len::Base(2.0 / 16.0),
                Len::Base(3.0 / 16.0),
                Len::Base(4.0 / 16.0),
                Len::Base(1.0 / 16.0)
            ]
        );
    }

    #[test]
    fn families() {
        assert_eq!(family("\"MS Mincho\", serif"), Some(Family::Serif));
        assert_eq!(family("微软雅黑, sans-serif"), Some(Family::Sans));
        assert_eq!(family("serif-ja-v, serif-ja, serif"), Some(Family::Serif));
        assert_eq!(family("MOEJ"), None);
        assert_eq!(family("\"STKaiti\", 楷体, serif"), Some(Family::Kai));
        assert_eq!(family("FangSong, 仿宋"), Some(Family::Kai));
        assert_eq!(family("DFKai-SB"), Some(Family::Kai));
    }

    #[test]
    fn colours() {
        assert_eq!(color("#fff"), Some(Some(Color32::WHITE)));
        assert_eq!(color("rgb(0, 0, 0)"), Some(Some(Color32::BLACK)));
        assert_eq!(color("nonsense"), None);
        assert_eq!(
            color_mix("color-mix(in srgb, #ffffff 50%, #000000)", None),
            Some(Some(Color32::from_rgb(128, 128, 128)))
        );
    }

    #[test]
    fn logical_properties_and_border_color_mix() {
        let parent = Style {
            color: Some(Color32::from_rgb(200, 200, 200)),
            ..Style::default()
        };
        let mut s = parent.inherit();
        let d = [
            decl("margin-inline", "4px 8px"),
            decl("padding-block", "2px"),
            decl("min-width", "1.5em"),
            decl(
                "border-inline-start",
                "2px solid color-mix(in srgb, currentColor 25%, transparent)",
            ),
        ];
        let refs: Vec<&Decl> = d.iter().collect();
        apply(&mut s, &parent, 1.0, &refs, false);
        assert_eq!(s.margin[3], Len::Base(4.0 / 16.0));
        assert_eq!(s.margin[1], Len::Base(8.0 / 16.0));
        assert_eq!(s.padding[0], Len::Base(2.0 / 16.0));
        assert_eq!(s.padding[2], Len::Base(2.0 / 16.0));
        assert_eq!(s.min_width, Len::Base(1.5));
        assert_eq!(s.border[3].style, LineStyle::Solid);
        assert_eq!(
            s.border[3].color,
            Some(Color32::from_rgba_unmultiplied(200, 200, 200, 64))
        );
    }
}
