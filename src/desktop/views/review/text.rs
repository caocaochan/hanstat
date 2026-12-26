//! A line of a card: text with ruby, and formulas, small pictures and
//! speakers inside it, set by the reader's typesetter.

use super::card::{CardEvent, CardView, Over};
use crate::icons::Icon;
use crate::store::RubySpan;
use crate::typography::{
    StyledTextSpan, TypesetParagraph, TypographyOpts, typeset_paragraph_cached_styled,
};
use crate::views::reader::LookupAnchor;
use crate::views::reader::paragraph::{RubyPaint, paint_ruby, typo_fallbacks};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Corners, CursorStyle, Element, ElementId, Entity,
    FontWeight, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement,
    LayoutId, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, RenderImage, SharedString, Style,
    Window, fill, font, point, px, size,
};
use std::ops::Range;
use std::sync::Arc;

/// Stands in the text for something that isn't text.
pub const OBJECT: char = '\u{FFFC}';

pub enum Thing {
    /// Its size and how far its bottom is below the line the text stands on.
    Image {
        image: Arc<RenderImage>,
        width: f32,
        height: f32,
        below: f32,
    },
    Speaker {
        sound: usize,
        size: f32,
        color: Hsla,
    },
}

#[derive(Clone)]
pub enum Hit {
    Sound(usize),
    Link(String),
}

pub struct CardText {
    pub view: Entity<CardView>,
    pub text: SharedString,
    pub font_family: SharedString,
    pub weight: FontWeight,
    pub font_size: f32,
    pub line_height: f32,
    pub opts: TypographyOpts,
    pub color: Hsla,
    pub spans: Vec<StyledTextSpan>,
    pub ruby: Vec<RubySpan>,
    pub things: Vec<(Range<usize>, Thing)>,
    pub hits: Vec<(Range<usize>, Hit)>,
    /// The word that is looked up.
    pub marked: Vec<Range<usize>>,
    pub mark: Hsla,
    /// What must not be looked up now.
    pub shut: Vec<Range<usize>>,
    /// As wide as there is room, else as wide as the text.
    pub fill: bool,
}

pub struct Ready {
    typeset: Arc<TypesetParagraph>,
    all: Hitbox,
    hits: Vec<(Vec<Hitbox>, Hit)>,
}

impl CardText {
    fn typeset(&self, wrap: f32, window: &mut Window, cx: &App) -> Arc<TypesetParagraph> {
        let mut f = font(self.font_family.clone());
        f.weight = self.weight;
        f.fallbacks = Some(typo_fallbacks(self.opts));
        let whole = |r: &&RubySpan| self.text[r.bytes.clone()].chars().count() > 1;
        let keep = self.ruby.iter().filter(whole).map(|r| r.bytes.clone());
        let keep: Vec<_> = keep.collect();
        typeset_paragraph_cached_styled(
            &self.text,
            &self.font_family,
            f,
            px(self.font_size),
            px(self.line_height),
            wrap,
            0.0,
            self.opts,
            &keep,
            &self.spans,
            window,
            cx,
        )
    }
}

fn widest(t: &TypesetParagraph) -> f32 {
    let end = |l: &crate::typography::TypesetLine| l.atoms.last().map(|a| a.hit_x + a.hit_w);
    t.lines.iter().filter_map(end).fold(0.0, f32::max)
}

impl IntoElement for CardText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for CardText {
    type RequestLayoutState = ();
    type PrepaintState = Ready;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        if self.fill {
            style.size.width = gpui::relative(1.0).into();
        }
        style.min_size.width = px(0.0).into();
        // The layout asks later, when this element is out of reach.
        let of = CardText {
            view: self.view.clone(),
            text: self.text.clone(),
            font_family: self.font_family.clone(),
            spans: self.spans.clone(),
            ruby: self.ruby.clone(),
            things: vec![],
            hits: vec![],
            marked: vec![],
            shut: vec![],
            ..*self
        };
        let id = window.request_measured_layout(style, move |known, room, window, cx| {
            let wrap = match (known.width, room.width) {
                (Some(w), _) | (None, AvailableSpace::Definite(w)) => f32::from(w),
                (None, AvailableSpace::MinContent) => of.font_size * 4.0,
                (None, AvailableSpace::MaxContent) => 4000.0,
            };
            let t = of.typeset(wrap.max(1.0), window, cx);
            let width = known.width.unwrap_or_else(|| px(widest(&t).ceil()));
            size(width, t.height())
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Ready {
        let typeset = self.typeset(f32::from(bounds.size.width).max(1.0), window, cx);
        let hits = self.hits.iter().map(|(range, hit)| {
            let rects = typeset.highlight_rects(bounds, range);
            let boxes = rects
                .into_iter()
                .map(|r| window.insert_hitbox(r.dilate(px(3.0)), HitboxBehavior::Normal));
            (boxes.collect(), hit.clone())
        });
        let hits = hits.collect();
        let all = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        Ready { typeset, all, hits }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        ready: &mut Ready,
        window: &mut Window,
        cx: &mut App,
    ) {
        let t = &ready.typeset;
        for r in self
            .marked
            .iter()
            .flat_map(|r| t.highlight_rects(bounds, r))
        {
            window.paint_quad(fill(r, self.mark).corner_radii(px(3.0)));
        }
        t.paint_styled_prefix(bounds.origin, self.color, &self.spans, None, window);
        let ruby = RubyPaint {
            text: &self.text,
            ruby: &self.ruby,
            font_family: &self.font_family,
            opts: self.opts,
            ink: self.color,
            generated_ink: self.color,
            reveal_bytes: None,
        };
        paint_ruby(t, &ruby, bounds, window, cx);
        let above = f32::from((t.line_height - t.ascent - t.descent) / 2.0 + t.ascent);
        for (range, thing) in &self.things {
            let place = t.lines.iter().enumerate().find_map(|(i, l)| {
                let atom = l.atoms.iter().find(|a| a.byte_range.start == range.start)?;
                Some((atom.hit_x, i as f32 * f32::from(t.line_height)))
            });
            let Some((x, top)) = place else { continue };
            let base = bounds.origin + point(px(x), px(top + above));
            match thing {
                Thing::Image {
                    image,
                    width,
                    height,
                    below,
                } => {
                    let at = base - point(px(0.0), px(height - below));
                    // On whole pixels, or thin strokes blur.
                    let scale = window.scale_factor();
                    let whole = |v: Pixels| px((f32::from(v) * scale).round() / scale);
                    let place = Bounds::new(
                        point(whole(at.x), whole(at.y)),
                        size(px(*width), px(*height)),
                    );
                    let _ = window.paint_image(place, Corners::default(), image.clone(), 0, false);
                }
                Thing::Speaker { size, color, .. } => {
                    let x = base.x + px(self.font_size * 0.35);
                    let y = base.y - px(self.font_size * 0.36 + size / 2.0);
                    let _ = window.paint_svg(
                        Bounds::new(point(x, y), gpui::size(px(*size), px(*size))),
                        Icon::Sound.path(false).into(),
                        Default::default(),
                        *color,
                        cx,
                    );
                }
            }
        }
        let (all, view) = (ready.all.clone(), self.view.clone());
        let (typeset, text) = (Arc::clone(t), self.text.clone());
        let shut = std::mem::take(&mut self.shut);
        let size_ = size(px(self.font_size), t.line_height);
        let above = match self.ruby.is_empty() {
            true => 0.0,
            false => self.font_size * 0.35,
        };
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() || !all.is_hovered(window) {
                return;
            }
            let Some(byte) = typeset.char_start_at(e.position - bounds.origin) else {
                return;
            };
            if text[byte..].starts_with(OBJECT) || shut.iter().any(|r| r.contains(&byte)) {
                return;
            }
            let over = Over {
                text: text.clone(),
                byte,
                at: e.position,
                place: Bounds::new(e.position, size_),
                anchor: Some(LookupAnchor::horizontal(typeset.clone(), bounds, above)),
                keys: e.modifiers,
            };
            view.update(cx, |_, cx| cx.emit(CardEvent::Over(Box::new(over))));
        });
        for (boxes, hit) in ready.hits.drain(..) {
            for b in &boxes {
                window.set_cursor_style(CursorStyle::PointingHand, b);
            }
            let view = self.view.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase.bubble()
                    && e.button == MouseButton::Left
                    && boxes.iter().any(|b| b.is_hovered(window))
                {
                    cx.stop_propagation();
                    let hit = hit.clone();
                    view.update(cx, |_, cx| {
                        cx.emit(match hit {
                            Hit::Sound(n) => CardEvent::Play(n),
                            Hit::Link(l) => CardEvent::Link(l),
                        });
                    });
                }
            });
        }
    }
}

/// So a list of lines can be built as one kind of thing.
impl From<CardText> for AnyElement {
    fn from(t: CardText) -> Self {
        t.into_any_element()
    }
}
