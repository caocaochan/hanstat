//! Draws a card's blocks (`hanstat_review::card`) in the user's theme.

use super::art::{Art, State};
use super::text::{CardText, Hit, OBJECT, Thing};
use crate::components::{ButtonVariant, button, text_input};
use crate::dict_popup::PopupConfig;
use crate::gloss::{GlossLine, GlossLineKind, ListColumns};
use crate::icons::{FONT_UI, Icon, icon};
use crate::store::RubySpan;
use crate::text_input::TextInput;
use crate::theme::{ReaderTheme, ReaderThemeGpui, YeduTheme, with_alpha};
use crate::typography::{KoBreaks, StyledTextSpan, TypographyOpts};
use crate::views::reader::LookupAnchor;
use crate::views::reader::popup_row::{
    gloss_line_gaps, gloss_line_size, gloss_pills_only, gloss_text, resolve_pitch_color,
    resolve_tone_color,
};
use gpui::{
    AnyElement, Bounds, Context, CursorStyle, Div, Entity, EventEmitter, FontWeight, Hsla,
    PathBuilder, Pixels, SharedString, StyledText, TextRun, Window, canvas, div, fill, font, img,
    point, prelude::*, px, size,
};
use hanstat_reading_core::ja::Accent;
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::typeset::{HyphenationMode, LatinOpts};
use hanstat_review::card::occlusion::State as Cover;
use hanstat_review::card::typed::{Compared, Mark, compare};
use hanstat_review::card::{
    self as cards, Block, Cell, Drawn, Fold, Line, Mask, Page, Picture, Pitch, Span, Style, Toned,
};
use hanstat_review::typography::{CardPart, word_size_for};
use std::cell::Cell as Count;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// The widest a card gets, before the user's text size.
pub const WIDEST: f32 = 760.0;
/// From here on pictures go beside the text.
const WIDE: f32 = 560.0;

pub enum CardEvent {
    /// A sound of `Drawn::sounds`.
    Play(usize),
    Link(String),
    /// Seen large.
    Enlarge(Box<Picture>),
    /// Enter in the field of a card to type on.
    Typed,
    /// The pointer is on a word.
    Over(Box<Over>),
    /// A part of the card was clicked while Card Appearance editing is active.
    SelectPart(CardPart),
}

/// Where the pointer is in the text of a card.
#[derive(Clone)]
pub struct Over {
    pub text: SharedString,
    pub byte: usize,
    pub at: gpui::Point<Pixels>,
    /// Of the character.
    pub place: Bounds<Pixels>,
    pub anchor: Option<LookupAnchor>,
    pub keys: gpui::Modifiers,
}

/// Resolved typography for one [`CardPart`].
#[derive(Clone, PartialEq)]
pub struct PartLook {
    pub font: SharedString,
    pub weight: FontWeight,
    /// Unscaled base size in logical px (before `scale` and `ui_scale`).
    pub size: f32,
    /// True when the user explicitly picked a font (not `Auto` default).
    pub custom_font: bool,
    /// Use reader typography options (e.g. Latin hyphenation/optical opts).
    pub reader_opts: bool,
    /// Whether this part came from a per-deck override.
    pub from_deck: bool,
}

/// Resolved typography for all 6 parts of a card.
#[derive(Clone, PartialEq)]
pub struct CardLookParts {
    pub scale: f32,
    pub larger_question: bool,
    pub parts: [PartLook; 6],
    /// When `Some`, clicking any part on the card emits `CardEvent::SelectPart`,
    /// and this active part is highlighted with a subtle accent border + badge.
    pub interactive_part: Option<CardPart>,
    /// True when editing a deck-override scope (uses teal accent tint).
    pub interactive_deck_scope: bool,
}

impl CardLookParts {
    pub fn part(&self, part: CardPart) -> &PartLook {
        &self.parts[part.index()]
    }

    pub fn default_for(lang: Option<Lang>, reader_font: SharedString, weight: FontWeight) -> Self {
        let lang_val = lang.unwrap_or(Lang::En);
        let ui: SharedString = FONT_UI.into();
        let gloss: SharedString = crate::icons::popup_body_font(lang_val).into();
        let reading_font = if lang_val == Lang::Ja {
            reader_font.clone()
        } else {
            ui.clone()
        };
        let make =
            |part: CardPart, font: SharedString, w: FontWeight, reader_opts: bool| PartLook {
                font,
                weight: w,
                size: part.default_size(),
                custom_font: false,
                reader_opts,
                from_deck: false,
            };
        Self {
            scale: 1.0,
            larger_question: true,
            parts: [
                make(CardPart::Word, reader_font.clone(), weight, true),
                make(
                    CardPart::Reading,
                    reading_font,
                    FontWeight::MEDIUM,
                    lang_val == Lang::Ja,
                ),
                make(CardPart::Meaning, ui.clone(), FontWeight::NORMAL, false),
                make(CardPart::Sentence, reader_font, weight, true),
                make(CardPart::Dictionary, gloss, FontWeight::NORMAL, false),
                make(CardPart::Notes, ui, FontWeight::NORMAL, false),
            ],
            interactive_part: None,
            interactive_deck_scope: false,
        }
    }
}

/// The user's colours and fonts.
#[derive(Clone)]
pub struct Look {
    pub th: YeduTheme,
    /// The same colours, for what is shared with the dictionary popup.
    pub rth: ReaderTheme,
    /// The reader's font for the card's language, and its weight.
    pub font: SharedString,
    pub weight: FontWeight,
    pub popup: PopupConfig,
    /// Per-part resolved flashcard typography.
    pub typo: CardLookParts,
}

impl Look {
    /// Whether a card looks the same with both.
    fn same(&self, o: &Self) -> bool {
        let of = |t: &YeduTheme| (t.dark, t.text, t.card_bg, t.mauve, t.ui_scale);
        of(&self.th) == of(&o.th)
            && (self.rth, &self.font, self.weight) == (o.rth, &o.font, o.weight)
            && self.typo == o.typo
            && format!("{:?}", self.popup) == format!("{:?}", o.popup)
    }
}

pub struct CardView {
    look: Look,
    art: Entity<Art>,
    card: Arc<Drawn>,
    answered: bool,
    /// Of the card with its edges.
    width: f32,
    /// By the place of the block.
    pages: HashMap<String, usize>,
    folds: HashMap<String, bool>,
    uncovered: bool,
    seen: HashSet<String>,
    input: Entity<TextInput>,
    typed: Option<Compared>,
    /// What the card asks for: not to be looked up on the question.
    asked: Vec<String>,
    /// The word in the popup: the text it is in, and where.
    marked: Option<(SharedString, Vec<Range<usize>>)>,
    /// Glossary lines that may be drawn now, and how many of them are left.
    /// Long entries take several frames: shaping one at once can be felt.
    lines: usize,
    left: Count<usize>,
    /// What comes next: its pictures are read before it is shown.
    ahead: Vec<Arc<Drawn>>,
}

/// More glossary lines with each frame.
const MORE_LINES: usize = 16;

impl EventEmitter<CardEvent> for CardView {}

/// How lines are written.
#[derive(Clone)]
struct Hand {
    size: f32,
    line: f32,
    color: Hsla,
    weight: FontWeight,
    font_family: SharedString,
    custom_font: bool,
    /// In the reader's font (applies reader typography opts).
    reader: bool,
    fill: bool,
}

fn rgb(c: Hsla) -> u32 {
    let c = c.to_rgb();
    let of = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (of(c.r) << 16) | (of(c.g) << 8) | of(c.b)
}

/// `3 Nov 2026`.
fn day(ms: i64) -> String {
    let secs = u64::try_from(ms / 1000).unwrap_or(0);
    let days = hanstat::reading_stats::local_calendar_day(secs);
    let date = jiff::civil::date(1970, 1, 1);
    let date = date.checked_add(jiff::Span::new().days(days as i64));
    date.map_or(String::new(), |d| d.strftime("%-d %b %Y").to_string())
}

/// The words a card is about, as text.
fn words(card: &Drawn) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for b in card.answer.iter().chain(&card.question) {
        let Block::Word { lines, .. } = b else {
            continue;
        };
        for l in lines {
            let word: String = l.spans.iter().map(|s| s.text.as_str()).collect();
            let word = word.trim();
            if !word.is_empty() && !out.iter().any(|w| w == word) {
                out.push(word.to_owned());
            }
        }
    }
    out
}

/// What the pitch does, for people who don't know the numbers yet.
fn pitch_name(p: &Pitch) -> String {
    let words = match p.name {
        "heiban" => "Flat",
        "atamadaka" => "First high",
        "nakadaka" => "Falls inside",
        _ => "Falls after",
    };
    format!("{words} [{}]", p.falls)
}

impl CardView {
    pub fn new(look: Look, art: Entity<Art>, cx: &mut Context<Self>) -> Self {
        let view = cx.entity().downgrade();
        let input = cx.new(|cx| {
            TextInput::new("Type the answer", None, cx).on_submit(move |_, _, cx| {
                let _ = view.update(cx, |_, cx| cx.emit(CardEvent::Typed));
            })
        });
        cx.observe(&art, |_, _, cx| cx.notify()).detach();
        Self {
            look,
            art,
            card: Arc::default(),
            answered: false,
            width: WIDEST,
            pages: HashMap::new(),
            folds: HashMap::new(),
            uncovered: false,
            seen: HashSet::new(),
            input,
            typed: None,
            asked: vec![],
            marked: None,
            lines: MORE_LINES,
            left: Count::new(0),
            ahead: vec![],
        }
    }

    /// Another card, its question first.
    pub fn show(&mut self, card: Arc<Drawn>, cx: &mut Context<Self>) {
        self.asked = words(&card);
        self.card = card;
        self.answered = false;
        self.pages.clear();
        self.folds.clear();
        self.seen.clear();
        self.uncovered = false;
        self.typed = None;
        self.lines = MORE_LINES;
        self.input.update(cx, |i, _| i.set_value(""));
        cx.notify();
    }

    /// The same card on the same side, after it was edited.
    pub fn redraw(&mut self, card: Arc<Drawn>, cx: &mut Context<Self>) {
        self.asked = words(&card);
        self.card = card;
        cx.notify();
    }

    pub fn ahead(&mut self, cards: Vec<Arc<Drawn>>, cx: &mut Context<Self>) {
        self.ahead.extend(cards);
        cx.notify();
    }

    fn read_ahead(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let room = self.inner();
        for card in std::mem::take(&mut self.ahead) {
            for block in card.question.iter().chain(&card.answer) {
                let (pictures, beside, room) = match block {
                    Block::Pictures { pictures } => (pictures, false, room),
                    Block::Split { pictures, .. } if room < self.sz(WIDE - 64.0) => {
                        (pictures, true, room)
                    }
                    Block::Split { pictures, .. } => (pictures, true, self.side(room)),
                    _ => continue,
                };
                let tall = self.tall(pictures, beside);
                for p in pictures {
                    if let Some(file) = &p.file {
                        let width = (self.across(p, room, tall).0 * window.scale_factor()).round();
                        let svg = p.ending == "svg";
                        self.art.update(cx, |a, cx| {
                            a.picture(file, svg, width as u32, p.blurred, cx);
                        });
                    }
                }
            }
        }
    }

    pub fn answer(&mut self, cx: &mut Context<Self>) {
        self.answered = true;
        self.lines = MORE_LINES;
        if let Some(right) = &self.card.expects {
            let typed = self.input.read(cx).value.clone();
            self.typed =
                (!typed.trim().is_empty()).then(|| compare(right, &typed, self.card.loose));
        }
        cx.notify();
    }

    /// Marks the word that is looked up.
    pub fn mark(&mut self, at: Option<(SharedString, Vec<Range<usize>>)>, cx: &mut Context<Self>) {
        if self.marked != at {
            self.marked = at;
            cx.notify();
        }
    }

    /// The word of the card, for a voice.
    pub fn spoken(&self) -> Option<&str> {
        self.asked.first().map(String::as_str)
    }

    /// Whether the user has to type here.
    pub fn typing(&self) -> bool {
        self.card.expects.is_some() && !self.answered
    }

    pub fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        if !self.look.same(&look) {
            self.look = look;
            cx.notify();
        }
    }

    /// The room there is.
    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = width.min(WIDEST * self.look.th.ui_scale);
        if (width - self.width).abs() >= 0.5 {
            self.width = width;
            cx.notify();
        }
    }

    /// Where the answer is typed.
    pub fn input(&self) -> &Entity<TextInput> {
        &self.input
    }

    fn sz(&self, base: f32) -> f32 {
        base * self.look.th.ui_scale
    }

    fn card_sz(&self, base: f32) -> f32 {
        base * self.look.typo.scale * self.look.th.ui_scale
    }

    fn wrap_part_zone(&self, part: CardPart, key: &str, inner: Div, cx: &mut Context<Self>) -> Div {
        let Some(active_part) = self.look.typo.interactive_part else {
            return inner;
        };
        let th = &self.look.th;
        let is_active = active_part == part;
        let (accent, accent_ink) = if self.look.typo.interactive_deck_scope {
            (th.teal, th.teal_ink)
        } else {
            (th.mauve, th.mauve_ink)
        };
        let soft_bg = with_alpha(accent, if th.dark { 0.14 } else { 0.10 });
        let hover_bg = with_alpha(accent, if th.dark { 0.09 } else { 0.06 });
        let border_col = with_alpha(accent, if is_active { 0.72 } else { 0.0 });
        let hover_border = with_alpha(accent, 0.45);
        let p_look = self.look.typo.part(part);
        let eff_px = (p_look.size * self.look.typo.scale).round() as u32;
        let badge_text = if p_look.from_deck {
            format!("{} · {eff_px}px · Deck", part.short_label())
        } else {
            format!("{} · {eff_px}px", part.short_label())
        };
        div().w_full().child(
            div()
                .id(SharedString::from(format!(
                    "card-zone-{}-{key}",
                    part.tag()
                )))
                .relative()
                .w_full()
                .rounded(px(9.0))
                .p(px(4.0))
                .border_1()
                .border_color(border_col)
                .when(is_active, |d| d.bg(soft_bg))
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(hover_bg).border_color(hover_border))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(CardEvent::SelectPart(part));
                }))
                .child(inner)
                .when(is_active, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(-9.0))
                            .right(px(6.0))
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded_full()
                            .bg(accent)
                            .text_size(px(10.0))
                            .font_family(FONT_UI)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if self.look.typo.interactive_deck_scope && !th.dark {
                                th.on_accent
                            } else if th.dark {
                                th.crust
                            } else {
                                let _ = accent_ink;
                                th.on_accent
                            })
                            .child(badge_text),
                    )
                }),
        )
    }

    fn opts(&self, reader: bool, center: bool) -> TypographyOpts {
        let lang = self.card.lang.unwrap_or(Lang::En);
        TypographyOpts {
            korean: lang.is_ko(),
            squeeze_punct: true,
            latin_gap: true,
            justify: false,
            centered: center,
            ko_breaks: KoBreaks::Auto,
            end_aligned: false,
            japanese: lang.is_ja(),
            traditional: self.card.traditional,
            latin: (reader && lang.is_latin()).then_some(LatinOpts {
                lang,
                hyphenate: HyphenationMode::Off,
                optical_margins: false,
                fr_canadian: false,
                hyphen_w: 0.0,
            }),
        }
    }

    // ------------------------------------------------------------- text

    fn hand(&self, style: Style) -> Hand {
        let th = &self.look.th;
        let up = if !self.answered && self.look.typo.larger_question {
            1.2
        } else {
            1.0
        };
        let (part, mult, line, color) = match style {
            Style::Lead => (CardPart::Meaning, up, 1.42, th.text),
            Style::Body => (CardPart::Meaning, 0.85, 1.5, th.text),
            Style::Sentence => (CardPart::Sentence, up, 1.6, th.text),
            Style::Quiet => (CardPart::Notes, 1.0, 1.5, th.subtext1),
        };
        let p = self.look.typo.part(part);
        Hand {
            size: self.card_sz(p.size * mult),
            line,
            color,
            weight: p.weight,
            font_family: p.font.clone(),
            custom_font: p.custom_font,
            reader: p.reader_opts,
            fill: true,
        }
    }

    fn line(
        &self,
        line: &Line,
        hand: &Hand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CardText {
        let th = &self.look.th;
        let accent = th.mauve_ink;
        let mut text = String::new();
        let mut spans: Vec<StyledTextSpan> = vec![];
        let mut ruby = vec![];
        let mut things = vec![];
        let mut hits = vec![];
        // The word that is asked for stays shut until the answer.
        let mut shut: Vec<Range<usize>> = vec![];
        // Room above and below the line the text stands on.
        let (mut up, mut down) = (0.0f32, 0.0f32);
        let all_small = line
            .spans
            .iter()
            .all(|s| s.small || s.text.trim().is_empty());
        // A formula with nothing beside it is what the line is about.
        let alone = line.spans.iter().any(|s| s.formula.is_some())
            && (line.spans.iter()).all(|s| s.formula.is_some() || s.text.trim().is_empty());
        let size = hand.size
            * match (all_small, alone) {
                (_, true) => 1.3,
                (true, _) => 0.86,
                _ => 1.0,
            };
        for s in &line.spans {
            let at = text.len();
            let color = if s.accent || s.link.is_some() {
                accent
            } else if s.muted {
                th.muted
            } else {
                hand.color
            };
            let thing = self.thing(s, size, color, window, cx);
            let mut wide = None;
            if let Some(thing) = thing {
                text.push(OBJECT);
                wide = Some(match &thing {
                    Thing::Image {
                        width,
                        height,
                        below,
                        ..
                    } => {
                        up = up.max(height - below);
                        down = down.max(*below);
                        *width
                    }
                    Thing::Speaker { sound, size: s, .. } => {
                        hits.push((at..text.len(), Hit::Sound(*sound)));
                        s + size * 0.5
                    }
                });
                things.push((at..text.len(), thing));
            } else if let Some(f) = &s.formula {
                text += &f.tex;
            } else {
                text += &s.text;
            }
            let range = at..text.len();
            if s.accent && !self.answered {
                shut.push(range.clone());
            }
            if let Some(r) = &s.ruby {
                ruby.push(RubySpan {
                    bytes: range.clone(),
                    text: r.clone(),
                    generated: false,
                });
            }
            if let Some(l) = &s.link {
                hits.push((range.clone(), Hit::Link(l.clone())));
            }
            let mono = s.mono || (s.formula.is_some() && wide.is_none());
            spans.push(StyledTextSpan {
                bytes: range,
                color: (color != hand.color).then_some(color),
                underline: s.underline || s.link.is_some(),
                strike: s.strike,
                italic: s.italic,
                bold: s.bold,
                opacity: 1.0,
                valign: u8::from(s.sup) + 2 * u8::from(s.sub && !s.sup),
                font_family: mono.then(|| MONO.into()),
                object: wide,
                picture: 0,
                ..Default::default()
            });
        }
        // Text stands about this far from the top and bottom of its line.
        let room = |of: f32, part: f32| (of - size * part) * 2.0 + size;
        let line_height = (size * hand.line).max(room(up, 0.86)).max(room(down, 0.14));
        if !self.answered {
            for w in &self.asked {
                shut.extend(text.match_indices(w).map(|(i, w)| i..i + w.len()));
            }
        }
        let text = SharedString::from(text);
        let marked = self.marked.as_ref().filter(|m| m.0 == text);
        CardText {
            view: cx.entity(),
            marked: marked.map(|m| m.1.clone()).unwrap_or_default(),
            mark: with_alpha(th.mauve, 0.30),
            shut,
            text,
            font_family: hand.font_family.clone(),
            weight: hand.weight,
            font_size: size,
            line_height: line_height.ceil(),
            opts: self.opts(hand.reader, line.center && hand.fill),
            color: hand.color,
            spans,
            ruby,
            things,
            hits,
            fill: hand.fill,
        }
    }

    /// A formula, a small picture or a sound inside a line.
    fn thing(
        &self,
        s: &Span,
        size: f32,
        color: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Thing> {
        let dots = window.scale_factor();
        if let Some(f) = &s.formula {
            let size = size * if f.display { 1.15 } else { 1.0 } * dots;
            let (color, accent) = (rgb(color), rgb(self.look.th.mauve_ink));
            let made = self
                .art
                .update(cx, |a, _| a.formula(&f.tex, f.display, size, color, accent))?;
            // One that is too long for the card gets smaller.
            let room = self.inner();
            let part = (room / (made.width / dots)).min(1.0);
            let of = |v: f32| v / dots * part;
            return Some(Thing::Image {
                width: of(made.width),
                height: of(made.height),
                below: of(made.height - made.baseline),
                image: made.image,
            });
        }
        if let Some(p) = &s.picture {
            let file = p.file.as_ref()?;
            let (w, h) = match (p.width, p.height) {
                (0, _) | (_, 0) => (size * 1.4, size * 1.4),
                (w, h) => {
                    let height = (h as f32).min(size * 1.5);
                    (height * w as f32 / h as f32, height)
                }
            };
            let width = (w * dots).ceil() as u32;
            let svg = p.ending == "svg";
            let (image, _) = self
                .art
                .update(cx, |a, cx| a.picture(file, svg, width, p.blurred, cx));
            return Some(Thing::Image {
                image: image?,
                width: w,
                height: h,
                below: h * 0.22,
            });
        }
        s.sound.map(|sound| Thing::Speaker {
            sound,
            size: size * 0.95,
            color: self.look.th.muted,
        })
    }

    /// The width inside the card's edges.
    fn inner(&self) -> f32 {
        self.width - 2.0 * self.edge()
    }

    fn edge(&self) -> f32 {
        self.sz(if self.width >= self.sz(WIDE) {
            32.0
        } else {
            18.0
        })
    }

    fn lines(
        &self,
        lines: &[Line],
        hand: Hand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut out = div().w_full().min_w_0().flex().flex_col();
        let mut hand = hand;
        let alone = hand.line;
        let spans = || lines.iter().flat_map(|l| &l.spans);
        // Lines with ruby and without stay evenly apart.
        if spans().any(|s| s.ruby.is_some()) {
            hand.line = 1.95;
        }
        // English on a card of another language is not for the reader's font
        // unless the user explicitly chose a font for this part.
        let lang = self.card.lang.unwrap_or(Lang::En);
        if !lang.is_latin() && !hand.custom_font && hand.reader {
            let wide = |s: &Span| s.text.chars().filter(|c| *c >= '\u{1100}').count();
            let all: usize = spans().map(|s| s.text.chars().count()).sum();
            let is_cjk_line = spans().map(wide).sum::<usize>() * 5 >= all;
            if !is_cjk_line {
                hand.reader = false;
                hand.font_family = FONT_UI.into();
            }
        }
        let columns = ListColumns::of(lines.iter().map(|l| (l.depth, l.marker.as_str())));
        for l in lines {
            if l.spans.is_empty() {
                out = out.child(div().h(px(hand.size * 0.6)));
                continue;
            }
            let mut hand = hand.clone();
            let ruby = l.spans.iter().any(|s| s.ruby.is_some());
            if !ruby && !l.spans.iter().any(|s| s.text.contains(|c| c >= '\u{1100}')) {
                hand.line = alone;
            }
            let text = self.line(l, &hand, window, cx);
            let depth = l.depth;
            if depth == 0 && l.marker.is_empty() {
                out = out.child(text);
                continue;
            }
            let height = text.line_height;
            let marker = div()
                .w(px(columns.column(depth.max(1)) * hand.size))
                .flex_none()
                .whitespace_nowrap()
                .text_size(px(hand.size))
                .line_height(px(height))
                .text_color(if l.marker.starts_with(|c: char| c.is_ascii_digit()) {
                    self.look.th.mauve_ink
                } else {
                    self.look.th.muted
                })
                .child(l.marker.clone());
            out = out.child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .pl(px(columns.indent(depth) * hand.size))
                    .child(marker)
                    .child(div().flex_1().min_w_0().child(text)),
            );
        }
        out
    }

    // ------------------------------------------------------------- word

    fn speaker(&self, sounds: &[usize], big: bool, cx: &mut Context<Self>) -> Option<Div> {
        if sounds.is_empty() {
            return None;
        }
        let th = &self.look.th;
        let (side, glyph) = if big { (76.0, 36.0) } else { (32.0, 18.0) };
        let mut row = div().flex().gap(th.sz(8.0)).flex_none();
        for &n in sounds {
            row = row.child(
                div()
                    .id(("card-sound", n))
                    .size(th.sz(side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(th.sz(if big { 18.0 } else { 8.0 }))
                    .bg(with_alpha(th.mauve, 0.18))
                    .hover(|s| s.bg(with_alpha(th.mauve, 0.28)))
                    .cursor(CursorStyle::PointingHand)
                    .child(icon(Icon::Sound, glyph, false, th.mauve_ink))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(CardEvent::Play(n)))),
            );
        }
        Some(row)
    }

    fn pitch(&self, p: &Pitch) -> Div {
        let th = &self.look.th;
        let accent = match p.name {
            "heiban" => Accent::Heiban,
            "atamadaka" => Accent::Atamadaka,
            "nakadaka" => Accent::Nakadaka,
            _ => Accent::Odaka,
        };
        let color = resolve_pitch_color(accent, &self.look.popup, th);
        let (step, fall, dot) = (self.sz(23.0), self.sz(16.0), self.sz(3.6));
        let high = p.high.clone();
        let wide = step * (high.len().max(1) - 1) as f32 + 2.0 * dot;
        div()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(th.sz(6.0))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let at = |i: usize| {
                            let y = if high[i] { 0.0 } else { fall };
                            bounds.origin + point(px(dot + step * i as f32), px(dot + y))
                        };
                        let mut path = PathBuilder::stroke(px(dot * 0.62));
                        for i in 0..high.len() {
                            match i {
                                0 => path.move_to(at(i)),
                                _ => path.line_to(at(i)),
                            }
                        }
                        if high.len() > 1
                            && let Ok(path) = path.build()
                        {
                            window.paint_path(path, color);
                        }
                        for i in 0..high.len() {
                            let half = px(dot);
                            let place = Bounds::new(
                                at(i) - point(half, half),
                                size(half * 2.0, half * 2.0),
                            );
                            window.paint_quad(fill(place, color).corner_radii(half));
                        }
                    },
                )
                .w(px(wide))
                .h(px(fall + 2.0 * dot)),
            )
            .child(
                div()
                    .text_size(th.sz(12.5))
                    .text_color(th.muted)
                    .whitespace_nowrap()
                    .child(pitch_name(p)),
            )
    }

    fn reading(&self, reading: &[Toned], fs: f32) -> Div {
        let th = &self.look.th;
        let cfg = &self.look.popup;
        let r_look = self.look.typo.part(CardPart::Reading);
        let row = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .text_size(px(fs))
            .line_height(px(fs * 1.4))
            .font_weight(r_look.weight)
            .font_family(r_look.font.clone());
        row.children(reading.iter().map(|t| {
            let color = if t.tone > 0 && cfg.tone_colors {
                resolve_tone_color(t.tone, cfg, th)
            } else {
                th.mauve_ink
            };
            // A space at an end would be lost.
            let text = t.text.replace(' ', "\u{a0}");
            div().text_color(color).child(text)
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn word(
        &self,
        lines: &[Line],
        reading: &[Toned],
        pitch: &[Pitch],
        sounds: &[usize],
        room: f32,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if lines.is_empty() {
            // Only to be heard.
            let row = div().w_full().flex().justify_center().py(px(self.sz(12.0)));
            return row.children(self.speaker(sounds, !self.answered, cx));
        }
        let center = !self.answered || lines.iter().any(|l| l.center);
        let scale = self.look.th.ui_scale;
        let ems = cards::ems(lines);
        // The pitches and the speakers stand beside the word, or under it if
        // it would have to break for them.
        let beside: f32 = (pitch.iter().take(3).map(|p| p.high.len() as f32 * 23.0))
            .map(|w| w.max(88.0) + 14.0)
            .chain((!sounds.is_empty()).then_some(sounds.len() as f32 * 40.0 - 8.0))
            .sum();
        let left = room / scale - beside - 16.0;
        let under = !center && beside > 0.0 && left < (ems + 0.1) * 40.0;
        let left = if center || under { room / scale } else { left };
        let word_part = self.look.typo.part(CardPart::Word);
        let fs = word_size_for(
            ems,
            left,
            !self.answered,
            word_part.size,
            self.look.typo.scale,
            self.look.typo.larger_question,
        ) * scale;
        let ruby = lines
            .iter()
            .flat_map(|l| &l.spans)
            .any(|s| s.ruby.is_some());
        let hand = Hand {
            size: fs,
            line: if ruby { 1.7 } else { 1.2 },
            color: self.look.th.text,
            weight: word_part.weight,
            font_family: word_part.font.clone(),
            custom_font: word_part.custom_font,
            reader: word_part.reader_opts,
            // The typesetter takes no line for shorter than four characters.
            fill: center && room >= fs * 4.0,
        };
        let mut col = div().min_w_0().flex().flex_col().items_center();
        if center {
            col = col.w_full();
        }
        if !reading.is_empty() {
            let read_part = self.look.typo.part(CardPart::Reading);
            let read_fs = self.card_sz(read_part.size);
            let read_el = self.reading(reading, read_fs);
            col =
                col.child(self.wrap_part_zone(CardPart::Reading, &format!("{key}.r"), read_el, cx));
        }
        let mut word_lines_col = div().min_w_0().flex().flex_col().items_center();
        if center {
            word_lines_col = word_lines_col.w_full();
        }
        for l in lines {
            let line = Line {
                center: hand.fill,
                ..l.clone()
            };
            word_lines_col = word_lines_col.child(self.line(&line, &hand, window, cx));
        }
        col =
            col.child(self.wrap_part_zone(CardPart::Word, &format!("{key}.w"), word_lines_col, cx));
        let mut side = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(self.sz(14.0)))
            .children(pitch.iter().take(3).map(|p| self.pitch(p)));
        side = side.children(self.speaker(sounds, false, cx));
        let bare = pitch.is_empty() && sounds.is_empty();
        if center {
            let col = div().w_full().flex().flex_col().items_center().child(col);
            return if bare {
                col
            } else {
                col.gap(px(self.sz(14.0))).child(side)
            };
        }
        if under {
            let out = div().w_full().flex().flex_col().items_start();
            return out.gap(px(self.sz(12.0))).child(col).child(side);
        }
        let row = div().w_full().flex().items_center().justify_between();
        let row = row.gap(px(self.sz(16.0))).child(col);
        if bare { row } else { row.child(side) }
    }

    // --------------------------------------------------------- pictures

    fn picture(
        &self,
        p: &Picture,
        room: f32,
        tall: f32,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = &self.look.th;
        let dots = window.scale_factor();
        let Some(file) = &p.file else {
            return self.no_picture(p, room);
        };
        let (w, h) = self.across(p, room, tall);
        let blurred = p.blurred && !self.seen.contains(&p.name);
        let svg = p.ending == "svg";
        let width = (w * dots).round() as u32;
        let over = p.over.as_ref();
        let (image, over) = self.art.update(cx, |a, cx| {
            let (image, state) = a.picture(file, svg, width, blurred, cx);
            let over = over.map(|o| a.picture(o, true, width, false, cx).0);
            ((image, state), over.flatten())
        });
        let (image, state) = image;
        if state == State::Broken {
            return self.no_picture(p, room);
        }
        let round = px(self.sz(10.0));
        let whole = |d: gpui::Img| d.absolute().size_full().rounded(round);
        let mut out = div()
            .id(SharedString::from(format!("card-pic-{key}")))
            .relative()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .rounded(round)
            .cursor(CursorStyle::PointingHand);
        out = match image {
            Some(i) => out.child(whole(img(i))),
            None => out.bg(with_alpha(th.surface1, 0.4)),
        };
        out = out.children(over.map(|i| whole(img(i))));
        if !p.masks.is_empty() {
            out = out.child(self.masks(&p.masks, w, h));
        }
        if blurred {
            out = out.child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .p(th.sz(9.0))
                            .rounded(th.sz(10.0))
                            .bg(with_alpha(th.card_bg, 0.82))
                            .child(icon(Icon::Reveal, 22.0, false, th.text)),
                    ),
            );
        }
        let of = p.clone();
        out.on_click(cx.listener(move |view, _, _, cx| {
            if of.blurred && view.seen.insert(of.name.clone()) {
                cx.notify();
            } else {
                cx.emit(CardEvent::Enlarge(Box::new(of.clone())));
            }
        }))
        .into_any_element()
    }

    fn no_picture(&self, p: &Picture, room: f32) -> AnyElement {
        let th = &self.look.th;
        let web = p.name.starts_with("http:") || p.name.starts_with("https:");
        let why = if web {
            "Picture on the web, not loaded"
        } else {
            "Picture missing"
        };
        div()
            .max_w(px(room))
            .flex()
            .items_center()
            .gap(th.sz(10.0))
            .px(th.sz(14.0))
            .py(th.sz(10.0))
            .rounded(th.sz(10.0))
            .bg(with_alpha(th.surface1, 0.35))
            .text_color(th.muted)
            .text_size(th.sz(13.0))
            .child(icon(Icon::Picture, 18.0, false, th.muted))
            .child(
                div()
                    .min_w_0()
                    .child(why)
                    .child(div().truncate().child(p.name.clone())),
            )
            .into_any_element()
    }

    fn masks(&self, masks: &[Mask], w: f32, h: f32) -> impl IntoElement + use<> {
        let th = self.look.th;
        let masks: Vec<Mask> = masks.to_vec();
        let uncovered = self.uncovered;
        let scale = th.ui_scale;
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, _, window, cx| {
                let at = |p: &(f32, f32)| bounds.origin + point(px(p.0 * w), px(p.1 * h));
                for m in &masks {
                    if let Some(label) = &m.label {
                        let fs = (label.size * h).clamp(9.0, h);
                        let run = |len| TextRun {
                            len,
                            font: font(FONT_UI),
                            color: th.text,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let mut from = at(&m.points[0]);
                        for part in label.text.lines() {
                            let line = window.text_system().shape_line(
                                part.to_owned().into(),
                                px(fs),
                                &[run(part.len())],
                                None,
                            );
                            let pad = px(fs * 0.2);
                            let place =
                                Bounds::new(from, size(line.width + pad * 2.0, px(fs * 1.3)));
                            window.paint_quad(fill(place, th.card_bg).corner_radii(px(3.0)));
                            let _ =
                                line.paint(from + point(pad, px(0.0)), px(fs * 1.3), window, cx);
                            from.y += px(fs * 1.3);
                        }
                        continue;
                    }
                    let open = m.state == Cover::Open || (uncovered && m.state == Cover::Covered);
                    let trace = |mut path: PathBuilder| {
                        for (i, p) in m.points.iter().enumerate() {
                            match i {
                                0 => path.move_to(at(p)),
                                _ => path.line_to(at(p)),
                            }
                        }
                        path.close();
                        path.build().ok()
                    };
                    if open {
                        if m.state == Cover::Open
                            && let Some(p) = trace(PathBuilder::stroke(px(2.5 * scale)))
                        {
                            window.paint_path(p, th.mauve);
                        }
                        continue;
                    }
                    let asked = m.state == Cover::Asked;
                    let color = if asked { th.mauve } else { th.overlay0 };
                    if let Some(p) = trace(PathBuilder::fill()) {
                        window.paint_path(p, Hsla { a: 1.0, ..color });
                    }
                    if !asked {
                        if let Some(p) = trace(PathBuilder::stroke(px(1.0))) {
                            window.paint_path(p, with_alpha(th.crust, 0.6));
                        }
                        continue;
                    }
                    let of = |f: fn(&(f32, f32)) -> f32, by: f32| {
                        let v = m.points.iter().map(f);
                        let (a, b) = v.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
                        ((a + b) / 2.0 * by, (b - a) * by)
                    };
                    let (cx_, mw) = of(|p| p.0, w);
                    let (cy_, mh) = of(|p| p.1, h);
                    let fs = (mh * 0.7).min(mw * 0.9).min(26.0 * scale);
                    if fs >= 6.0 {
                        let run = TextRun {
                            len: 1,
                            font: gpui::Font {
                                weight: FontWeight::SEMIBOLD,
                                ..font(FONT_UI)
                            },
                            color: th.on_accent,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let q = window
                            .text_system()
                            .shape_line("?".into(), px(fs), &[run], None);
                        let from = point(px(cx_) - q.width / 2.0, px(cy_ - fs * 0.6));
                        let _ = q.paint(bounds.origin + from, px(fs * 1.2), window, cx);
                    }
                }
            },
        )
        .absolute()
        .size_full()
    }

    /// How large a picture is drawn.
    fn across(&self, p: &Picture, room: f32, tall: f32) -> (f32, f32) {
        let shape = match (p.width, p.height) {
            (0, _) | (_, 0) => 1.5,
            (w, h) => w as f32 / h as f32,
        };
        let natural = if p.width == 0 || p.ending == "svg" {
            room
        } else {
            p.width as f32 * self.look.th.ui_scale.max(1.0)
        };
        let w = natural.min(room).min(tall * shape).max(1.0);
        (w, w / shape)
    }

    fn tall(&self, pictures: &[Picture], beside: bool) -> f32 {
        let masked = pictures
            .iter()
            .any(|p| !p.masks.is_empty() || p.over.is_some());
        self.sz(match (masked, beside) {
            (true, _) => 520.0,
            (_, true) => 300.0,
            _ => 340.0,
        })
    }

    /// The width of pictures beside the text.
    fn side(&self, room: f32) -> f32 {
        (room * 0.36).min(self.sz(250.0))
    }

    fn pictures(
        &self,
        pictures: &[Picture],
        room: f32,
        beside: bool,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let tall = self.tall(pictures, beside);
        let gap = self.sz(10.0);
        let mut row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(gap));
        for (i, p) in pictures.iter().enumerate() {
            row = row.child(self.picture(p, room, tall, &format!("{key}.{i}"), window, cx));
        }
        let covered =
            |p: &Picture| p.file.is_some() && p.masks.iter().any(|m| m.state == Cover::Covered);
        if !(self.answered && pictures.iter().any(covered)) {
            return row;
        }
        let (label, which) = match self.uncovered {
            true => ("Cover again", Icon::Conceal),
            false => ("Uncover all", Icon::Reveal),
        };
        let button = button(
            SharedString::from(format!("card-uncover-{key}")),
            label,
            Some(which),
            ButtonVariant::Ghost,
            false,
            &self.look.th,
        );
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(gap))
            .child(row)
            .child(button.on_click(cx.listener(|view, _, _, cx| {
                view.uncovered = !view.uncovered;
                cx.notify();
            })))
    }

    // ----------------------------------------------------------- blocks

    fn blocks(
        &self,
        blocks: &[Block],
        room: f32,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut out = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(self.sz(14.0)));
        for (i, b) in blocks.iter().enumerate() {
            let key = format!("{key}.{i}");
            out = out.child(self.block(b, room, &key, window, cx));
        }
        out
    }

    fn block(
        &self,
        b: &Block,
        room: f32,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let th = &self.look.th;
        match b {
            Block::Word {
                lines,
                reading,
                pitch,
                sounds,
            } => self.word(lines, reading, pitch, sounds, room, key, window, cx),
            Block::Text { style, lines } => {
                let part = match style {
                    Style::Sentence => CardPart::Sentence,
                    Style::Lead | Style::Body => CardPart::Meaning,
                    Style::Quiet => CardPart::Notes,
                };
                let body = self.lines(lines, self.hand(*style), window, cx);
                self.wrap_part_zone(part, key, body, cx)
            }
            Block::Pictures { pictures } => self.pictures(pictures, room, false, key, window, cx),
            Block::Split { blocks, pictures } => {
                let gap = self.sz(24.0);
                if room < self.sz(WIDE - 64.0) {
                    return div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(self.sz(14.0)))
                        .child(self.pictures(pictures, room, true, key, window, cx))
                        .child(self.blocks(blocks, room, key, window, cx));
                }
                let side = self.side(room);
                let main = room - side - gap;
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(gap))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.blocks(blocks, main, key, window, cx)),
                    )
                    .child(
                        div()
                            .w(px(side))
                            .flex_none()
                            .child(self.pictures(pictures, side, true, key, window, cx)),
                    )
            }
            Block::Pages { pages } => self.pages(pages, room, key, window, cx),
            Block::Folds { folds } => self.folds(folds, room, key, window, cx),
            Block::Gloss { title, at } => {
                let lines = self.card.glosses.get(*at).map_or(&[][..], |g| g);
                let mut out = div().w_full().flex().flex_col();
                if !title.is_empty() {
                    out = out.child(
                        div()
                            .pb(th.sz(4.0))
                            .text_size(th.sz(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.muted)
                            .child(title.clone()),
                    );
                }
                let out = out.child(self.gloss(lines, key, cx));
                self.wrap_part_zone(CardPart::Dictionary, key, out, cx)
            }
            Block::Table { rows } => self.table(rows, window, cx),
            Block::Type => self.typed(window, cx),
            Block::Rule => div()
                .w_full()
                .h(px(1.0))
                .my(px(self.sz(4.0)))
                .bg(th.hairline),
        }
    }

    fn pages(
        &self,
        pages: &[Page],
        room: f32,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let th = &self.look.th;
        let n = self.pages.get(key).copied().unwrap_or(0);
        let Some(page) = pages.get(n).or(pages.first()) else {
            return div();
        };
        let body = self.blocks(&page.blocks, room, &format!("{key}.{n}"), window, cx);
        let count = pages.len();
        if count < 2 {
            return body;
        }
        let turn = |id: &str, which: Icon, to: usize, cx: &mut Context<Self>| {
            let of = key.to_owned();
            div()
                .id(SharedString::from(format!("card-{id}-{key}")))
                .p(th.sz(6.0))
                .rounded(th.sz(7.0))
                .hover(|s| s.bg(th.hover_fill))
                .cursor(CursorStyle::PointingHand)
                .child(icon(which, 16.0, false, th.subtext1))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.pages.insert(of.clone(), to);
                    cx.notify();
                }))
        };
        let dots = (count <= 8).then(|| {
            div().flex().gap(th.sz(6.0)).children((0..count).map(|i| {
                div().size(th.sz(6.0)).rounded_full().bg(if i == n {
                    th.mauve
                } else {
                    th.surface1
                })
            }))
        });
        let mut label = format!("Example {} of {count}", n + 1);
        if let Some(at) = page.at {
            label += &format!(" · {}", day(at));
        }
        body.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(th.sz(10.0))
                .child(turn("back", Icon::Previous, (n + count - 1) % count, cx))
                .children(dots)
                .child(
                    div()
                        .text_size(th.sz(13.0))
                        .text_color(th.muted)
                        .child(label),
                )
                .child(turn("next", Icon::Next, (n + 1) % count, cx)),
        )
    }

    fn folds(
        &self,
        folds: &[Fold],
        room: f32,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let th = &self.look.th;
        // The arrows stand where the text above begins.
        let mut row = div().flex().flex_wrap().gap(th.sz(8.0)).mx(th.sz(-8.0));
        if !self.answered {
            row = row.justify_center();
        }
        let mut below = vec![];
        for (i, f) in folds.iter().enumerate() {
            let key = format!("{key}.{i}");
            let empty = f.blocks.is_empty();
            let open = !empty && self.folds.get(&key).copied().unwrap_or(f.open);
            let caret = if open { Icon::Collapse } else { Icon::Expand };
            let mut head = div()
                .id(SharedString::from(format!("card-fold-{key}")))
                .flex()
                .items_center()
                .gap(th.sz(6.0))
                .px(th.sz(8.0))
                .py(th.sz(4.0))
                .rounded(th.sz(7.0))
                .text_size(th.sz(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.subtext1);
            if !empty {
                let of = key.clone();
                head = head
                    .child(icon(caret, 13.0, false, th.muted))
                    .hover(|s| s.bg(th.hover_fill))
                    .cursor(CursorStyle::PointingHand)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.folds.insert(of.clone(), !open);
                        cx.notify();
                    }));
            }
            head = head.child(f.title.clone());
            if !f.note.is_empty() {
                head = head.child(div().text_color(th.muted).child(f.note.clone()));
            }
            row = row.child(head);
            if open {
                let body = self.blocks(&f.blocks, room - self.sz(20.0), &key, window, cx);
                below.push(
                    div()
                        .w_full()
                        .px(th.sz(10.0))
                        .py(th.sz(8.0))
                        .rounded(th.sz(10.0))
                        .bg(with_alpha(th.surface0, 0.45))
                        .child(body),
                );
            }
        }
        let out = div().w_full().flex().flex_col().gap(th.sz(8.0));
        let out = match self.answered && !key.ends_with(".0") {
            true => out.pt(th.sz(8.0)).border_t_1().border_color(th.hairline),
            false => out,
        };
        out.child(row).children(below)
    }

    fn gloss(&self, lines: &[GlossLine], key: &str, cx: &mut Context<Self>) -> Div {
        let (th, rth) = (&self.look.th, &self.look.rth);
        let dict_part = self.look.typo.part(CardPart::Dictionary);
        let fs = self.card_sz(dict_part.size);
        let lh = (fs * 1.5).round();
        let mut starts: HashMap<u32, bool> = HashMap::new();
        for l in lines.iter().filter(|l| l.summary != 0) {
            let of = format!("{key}/{}", l.summary);
            let open = self.folds.get(&of).copied().unwrap_or(l.open);
            starts.insert(l.summary, open);
        }
        let mut out = div()
            .w_full()
            .flex()
            .flex_col()
            .font_family(dict_part.font.clone())
            .font_weight(dict_part.weight);
        let mut before = None;
        let columns = ListColumns::of(lines.iter().map(|l| (l.depth, l.marker.as_str())));
        for (i, l) in lines.iter().enumerate() {
            if l.folds.iter().any(|f| starts.get(f) == Some(&false)) {
                continue;
            }
            let folds = l.summary != 0;
            let open = starts.get(&l.summary).copied().unwrap_or(true);
            let of = gloss_text(l, folds, open, rth, th);
            if of.text.trim().is_empty() {
                continue;
            }
            let (row_fs, row_lh) = gloss_line_size(l, fs, lh);
            let (above, under) = gloss_line_gaps(l, before);
            before = Some(l.kind);
            let left = self.left.get();
            self.left.set(left.saturating_sub(1));
            if left == 0 {
                break;
            }
            let small = if gloss_pills_only(l) { 0.82 } else { 1.0 };
            let words = SharedString::from(of.text);
            let text = StyledText::new(words.clone()).with_highlights(of.highlights);
            let layout = text.layout().clone();
            let over_layout = layout.clone();
            let over = cx.listener(move |_, e: &gpui::MouseMoveEvent, _, cx| {
                let Ok(byte) = over_layout.index_for_position(e.position) else {
                    return;
                };
                let Some(at) = over_layout.position_for_index(byte) else {
                    return;
                };
                cx.emit(CardEvent::Over(Box::new(Over {
                    text: words.clone(),
                    byte,
                    at: e.position,
                    place: Bounds::new(at, size(px(row_fs), px(row_lh))),
                    anchor: None,
                    keys: e.modifiers,
                })));
            });
            let bar = match l.kind {
                GlossLineKind::Example => Some(with_alpha(th.teal, 0.45)),
                GlossLineKind::Note => Some(with_alpha(rth.accent(), 0.38)),
                _ => None,
            };
            let mut body = div().flex_1().min_w_0().child(text).on_mouse_move(over);
            if !of.links.is_empty() {
                let links = of.links;
                let has_external = links
                    .iter()
                    .any(|(_, u)| u.starts_with("https://") || u.starts_with("http://"));
                if has_external {
                    let click_layout = layout.clone();
                    body = body.cursor(CursorStyle::PointingHand).on_mouse_up(
                        gpui::MouseButton::Left,
                        cx.listener(move |_, e: &gpui::MouseUpEvent, _, cx| {
                            if let Ok(byte) = click_layout.index_for_position(e.position)
                                && let Some((_, url)) =
                                    links.iter().find(|(r, _)| r.contains(&byte))
                                && (url.starts_with("https://") || url.starts_with("http://"))
                            {
                                cx.emit(CardEvent::Link(url.clone()));
                            }
                        }),
                    );
                }
            }
            if let Some(bar) = bar {
                body = body.pl(px(7.0)).border_l_2().border_color(bar);
            }
            let mut row = div()
                .id(SharedString::from(format!("card-gloss-{key}-{i}")))
                .w_full()
                .flex()
                .items_start()
                .gap(px(4.0))
                .pl(px(columns.indent(l.depth) * fs))
                .pt(px(above))
                .pb(px(under))
                .text_size(px(row_fs * small))
                .line_height(px(row_lh))
                .text_color(if l.kind == GlossLineKind::Footer {
                    th.muted
                } else {
                    th.text
                });
            if l.depth > 0 {
                let dot = l.marker == "•";
                row = row.child(
                    div()
                        .w(px(columns.column(l.depth) * fs - 4.0))
                        .flex_none()
                        .whitespace_nowrap()
                        .text_color(if dot { th.muted } else { rth.accent() })
                        .child(l.marker.clone()),
                );
            }
            if folds {
                row = row.child(
                    div()
                        .h(px(row_lh))
                        .flex_none()
                        .flex()
                        .items_center()
                        .child(icon(
                            if open { Icon::Expand } else { Icon::Next },
                            11.5,
                            false,
                            rth.accent(),
                        )),
                );
            }
            row = row.child(body);
            if folds {
                let of = format!("{key}/{}", l.summary);
                row = row.cursor(CursorStyle::PointingHand).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.folds.insert(of.clone(), !open);
                        cx.notify();
                    },
                ));
            }
            out = out.child(row);
        }
        out
    }

    fn table(&self, rows: &[Vec<Cell>], window: &mut Window, cx: &mut Context<Self>) -> Div {
        let th = &self.look.th;
        let wide = |r: &Vec<Cell>| r.iter().map(|c| c.wide.max(1)).sum::<u32>();
        let columns = rows.iter().map(wide).max().unwrap_or(1).max(1) as f32;
        let mut out = div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(th.sz(8.0))
            .border_1()
            .border_color(th.hairline);
        for (i, r) in rows.iter().enumerate() {
            let mut row = div().w_full().flex();
            if i > 0 {
                row = row.border_t_1().border_color(th.hairline);
            }
            for (j, c) in r.iter().enumerate() {
                let mut hand = self.hand(Style::Body);
                if c.head {
                    hand.weight = FontWeight::SEMIBOLD;
                }
                let mut cell = div()
                    .w(gpui::relative(c.wide.max(1) as f32 / columns))
                    .min_w_0()
                    .px(th.sz(10.0))
                    .py(th.sz(6.0));
                if c.head {
                    cell = cell.bg(with_alpha(th.surface0, 0.5));
                }
                if j > 0 {
                    cell = cell.border_l_1().border_color(th.hairline);
                }
                row = row.child(cell.child(self.lines(&c.lines, hand, window, cx)));
            }
            out = out.child(row);
        }
        out
    }

    fn typed(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let th = &self.look.th;
        let center = div().w_full().flex().justify_center();
        if !self.answered {
            let field = div().w(px(self.sz(360.0).min(self.inner())));
            return center.child(field.child(text_input(&self.input, th, window, cx)));
        }
        let sent_part = self.look.typo.part(CardPart::Sentence);
        let fs = self.card_sz((sent_part.size * 1.1).clamp(16.0, 44.0));
        let row = |parts: &[(Mark, String)]| {
            let part = |(m, s): &(Mark, String)| {
                let color = match m {
                    Mark::Right => th.green_ink,
                    Mark::Wrong => th.red_ink,
                    Mark::Missing => th.muted,
                };
                let part = div().text_color(color).child(s.replace(' ', "\u{a0}"));
                match m {
                    Mark::Right => part,
                    Mark::Wrong => part.bg(with_alpha(th.red, 0.14)).rounded(px(3.0)),
                    Mark::Missing => part.border_b_2().border_color(th.muted),
                }
            };
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .children(parts.iter().map(part))
        };
        let box_ = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(th.sz(6.0))
            .font_family(sent_part.font.clone())
            .font_weight(sent_part.weight)
            .text_size(px(fs))
            .line_height(px(fs * 1.35));
        let right = self.card.expects.clone().unwrap_or_default();
        match &self.typed {
            None => box_.child(div().text_color(th.text).child(right)),
            Some(c) if c.same => box_.child(
                div()
                    .flex()
                    .items_center()
                    .gap(th.sz(8.0))
                    .text_color(th.green_ink)
                    .child(icon(Icon::Confirm, 18.0, false, th.green_ink))
                    .child(right),
            ),
            Some(c) => box_
                .child(row(&c.typed))
                .child(icon(Icon::Expand, 14.0, false, th.muted))
                .child(row(&c.right)),
        }
    }
}

impl Render for CardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.art.update(cx, |a, cx| a.trim(window, cx));
        self.read_ahead(window, cx);
        // One more than there may be, to know that some are missing.
        self.left.set(self.lines + 1);
        let th = self.look.th;
        let card = self.card.clone();
        let (side, key) = match self.answered {
            true => (&card.answer, "a"),
            false => (&card.question, "q"),
        };
        let body = self.blocks(side, self.inner(), key, window, cx);
        if self.left.get() == 0 {
            self.lines += MORE_LINES;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let edge = px(self.edge());
        let out = div()
            .w(px(self.width))
            .flex_none()
            .px(edge)
            .font_family(FONT_UI)
            .text_color(th.text);
        if !self.answered {
            return out.child(body);
        }
        out.py(px(self.sz(24.0)))
            .rounded(th.sz(16.0))
            .border_1()
            .border_color(th.card_border)
            .bg(th.card_bg)
            .child(body)
    }
}

/// On every computer, or the closest there is.
const MONO: &str = if cfg!(windows) {
    "Consolas"
} else if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "monospace"
};
