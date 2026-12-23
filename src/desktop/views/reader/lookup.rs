//! Where a lookup points: anchors and the text and glosses a modifier key can look up.

use super::*;

#[derive(Clone)]
pub(super) enum LookupAnchorKind {
    Horizontal {
        typeset: Arc<TypesetParagraph>,
        bounds: Bounds<Pixels>,
        /// Extra clearance above the highlight box for horizontal ruby (0 when none).
        ruby_above: f32,
    },
    Vertical {
        all_columns: Arc<Vec<Vec<VCellBase>>>,
        col_range: Range<usize>,
        bounds: Bounds<Pixels>,
        font_size: f32,
        line_height: f32,
        margin_scale: f32,
        /// Extra clearance right of the column for vertical ruby / emphasis marks (0 when none).
        ruby_right: f32,
    },
    /// Text in a comic's picture.
    Boxes {
        bubble: Arc<hanstat_comics::bubbles::Bubble>,
        /// The page's corner in the window, and the size of one of its pixels.
        corner: gpui::Point<Pixels>,
        scale: f32,
        area: Bounds<Pixels>,
    },
}

/// The room a popup needs beside or below a bubble.
pub(super) const BESIDE_BUBBLE: (f32, f32) = (330.0, 240.0);

/// Layout context used after a dictionary lookup returns its matched byte ranges so the
/// popup anchors to the full word's bounds (including ruby) and picks the right orientation.
#[derive(Clone)]
pub struct LookupAnchor(pub(super) LookupAnchorKind);

impl LookupAnchor {
    pub(super) fn horizontal(
        typeset: Arc<TypesetParagraph>,
        bounds: Bounds<Pixels>,
        ruby_above: f32,
    ) -> Self {
        Self(LookupAnchorKind::Horizontal {
            typeset,
            bounds,
            ruby_above,
        })
    }

    pub(super) fn vertical(
        all_columns: Arc<Vec<Vec<VCellBase>>>,
        col_range: Range<usize>,
        bounds: Bounds<Pixels>,
        font_size: f32,
        line_height: f32,
        margin_scale: f32,
        ruby_right: f32,
    ) -> Self {
        Self(LookupAnchorKind::Vertical {
            all_columns,
            col_range,
            bounds,
            font_size,
            line_height,
            margin_scale,
            ruby_right,
        })
    }

    pub fn boxes(
        bubble: Arc<hanstat_comics::bubbles::Bubble>,
        corner: gpui::Point<Pixels>,
        scale: f32,
        area: Bounds<Pixels>,
    ) -> Self {
        Self(LookupAnchorKind::Boxes {
            bubble,
            corner,
            scale,
            area,
        })
    }

    pub fn is_vertical(&self) -> bool {
        match &self.0 {
            LookupAnchorKind::Vertical { .. } => true,
            LookupAnchorKind::Horizontal { .. } => false,
            LookupAnchorKind::Boxes { bubble, .. } => bubble.vertical,
        }
    }

    /// Return `(exclusion_bounds, anchor_origin)` covering all highlighted characters of
    /// `ranges` (plus ruby clearance on top for horizontal, or on the right for vertical).
    pub fn resolve_bounds(
        &self,
        para_idx: usize,
        ranges: &[Range<usize>],
        fallback: Bounds<Pixels>,
    ) -> (Bounds<Pixels>, gpui::Point<Pixels>) {
        match &self.0 {
            LookupAnchorKind::Boxes {
                bubble,
                corner,
                scale,
                area,
            } => {
                let on_screen = |r: &hanstat_comics::text::Rect| {
                    Bounds::new(
                        point(corner.x + px(r.x0 * scale), corner.y + px(r.y0 * scale)),
                        size(px(r.width() * scale), px(r.height() * scale)),
                    )
                };
                let rects: Vec<Bounds<Pixels>> = ranges
                    .iter()
                    .flat_map(|r| bubble.rects(r.clone()))
                    .map(|r| on_screen(&r))
                    .collect();
                let Some(first) = rects.first() else {
                    return (fallback, fallback.origin);
                };
                // Beside the whole bubble while there is room, so its text
                // stays readable.
                let whole = on_screen(&bubble.rect);
                let room = if bubble.vertical {
                    (whole.left() - area.left()).max(area.right() - whole.right())
                        >= px(BESIDE_BUBBLE.0)
                } else {
                    (whole.top() - area.top()).max(area.bottom() - whole.bottom())
                        >= px(BESIDE_BUBBLE.1)
                };
                (
                    if room { whole } else { union_bounds(&rects) },
                    first.origin,
                )
            }
            LookupAnchorKind::Horizontal {
                typeset,
                bounds,
                ruby_above,
            } => {
                let mut rects: Vec<Bounds<Pixels>> = Vec::new();
                for r in ranges {
                    rects.extend(typeset.highlight_rects(*bounds, r));
                }
                if rects.is_empty() {
                    let top = f32::from(fallback.origin.y) - *ruby_above;
                    let h = f32::from(fallback.size.height) + *ruby_above;
                    return (
                        Bounds::new(
                            point(fallback.origin.x, px(top)),
                            size(fallback.size.width, px(h)),
                        ),
                        fallback.origin,
                    );
                }
                let anchor_origin = rects[0].origin;
                let union = union_bounds(&rects);
                let top = f32::from(union.origin.y) - *ruby_above;
                let h = f32::from(union.size.height) + *ruby_above;
                (
                    Bounds::new(
                        point(union.origin.x, px(top)),
                        size(union.size.width, px(h)),
                    ),
                    anchor_origin,
                )
            }
            LookupAnchorKind::Vertical {
                all_columns,
                col_range,
                bounds,
                font_size,
                line_height,
                margin_scale,
                ruby_right,
            } => {
                let rects = VerticalPageElement::highlight_rects(
                    all_columns,
                    col_range,
                    *bounds,
                    *font_size,
                    *line_height,
                    *margin_scale,
                    para_idx,
                    ranges,
                );
                if rects.is_empty() {
                    let w = f32::from(fallback.size.width) + *ruby_right;
                    return (
                        Bounds::new(fallback.origin, size(px(w), fallback.size.height)),
                        fallback.origin,
                    );
                }
                let anchor_origin = rects[0].origin;
                let union = union_bounds(&rects);
                let w = f32::from(union.size.width) + *ruby_right;
                (
                    Bounds::new(union.origin, size(px(w), union.size.height)),
                    anchor_origin,
                )
            }
        }
    }
}

pub(super) fn union_bounds(rects: &[Bounds<Pixels>]) -> Bounds<Pixels> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for r in rects {
        min_x = min_x.min(f32::from(r.origin.x));
        min_y = min_y.min(f32::from(r.origin.y));
        max_x = max_x.max(f32::from(r.right()));
        max_y = max_y.max(f32::from(r.bottom()));
    }
    Bounds::new(
        point(px(min_x), px(min_y)),
        size(px((max_x - min_x).max(1.0)), px((max_y - min_y).max(1.0))),
    )
}

#[derive(Clone)]
pub(super) enum ReaderHoverTarget {
    Paragraph {
        hitbox: Hitbox,
        bounds: Bounds<Pixels>,
        chapter_idx: usize,
        para_idx: usize,
        byte_offset: usize,
        text: SharedString,
        font_size: Pixels,
        line_height: Pixels,
        typeset: Arc<TypesetParagraph>,
        ruby_above: f32,
    },
    VerticalPage {
        hitbox: Hitbox,
        bounds: Bounds<Pixels>,
        chapter_idx: usize,
        all_columns: Arc<Vec<Vec<VCellBase>>>,
        col_range: Range<usize>,
        font_size: f32,
        line_height: f32,
        margin_scale: f32,
        ruby_right: f32,
    },
    Comic {
        hitbox: Hitbox,
    },
}

#[derive(Clone)]
pub(super) struct PopupGlossTarget {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) level: usize,
    pub(super) text: String,
    pub(super) text_layout: TextLayout,
    /// Cross-reference links in `text`: over one, the link's word is
    /// looked up instead of the text from the pointer on.
    pub(super) links: Vec<(Range<usize>, String)>,
    pub(super) dict_idx: Option<usize>,
    pub(super) is_example: bool,
}

/// A painted text of a popup, for selecting.
pub(super) struct PopupTextTarget {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) level: usize,
    pub(super) row: usize,
    pub(super) part: usize,
    pub(super) text: SharedString,
    pub(super) layout: TextLayout,
    pub(super) action: bool,
    /// First and last part of the text it is a piece of.
    pub(super) joined: Option<(usize, usize)>,
}

pub(super) struct PopupGlossHit {
    pub(super) level: usize,
    pub(super) text: String,
    pub(super) byte_idx: usize,
    pub(super) dict_idx: Option<usize>,
    pub(super) is_explicit_link: bool,
    pub(super) is_example: bool,
}

/// Painted Reader text & popup-gloss hit targets for modifier-only (`Shift`/`Alt`/`Ctrl`) lookup.
///
/// GPUI dispatches `ModifiersChangedEvent` only along the focused element's ancestor dispatch path,
/// not to unfocused sibling elements like `ReaderParagraph` or `VerticalPageElement`. Registering
/// painted hitboxes here lets the root shell (`yedu-root`) trigger hover lookup immediately when
/// the modifier key is pressed without waiting for a `MouseMoveEvent`.
#[derive(Clone, Default)]
pub struct ReaderModifierLookupTargets {
    pub(super) reader: Rc<RefCell<Vec<ReaderHoverTarget>>>,
    pub(super) popup_gloss: Rc<RefCell<Vec<PopupGlossTarget>>>,
    pub(super) popup_text: Rc<RefCell<Vec<PopupTextTarget>>>,
}

impl ReaderModifierLookupTargets {
    pub fn clear_reader(&self) {
        self.reader.borrow_mut().clear();
    }

    /// A comic's pages: what is where is asked when a key is pressed.
    pub fn register_comic(&self, hitbox: Hitbox) {
        self.reader
            .borrow_mut()
            .push(ReaderHoverTarget::Comic { hitbox });
    }

    pub fn clear_popup_gloss(&self) {
        self.popup_gloss.borrow_mut().clear();
        self.popup_text.borrow_mut().clear();
    }

    pub(super) fn clear_popup_gloss_level(&self, level: usize) {
        self.popup_gloss.borrow_mut().retain(|t| t.level != level);
        self.popup_text.borrow_mut().retain(|t| t.level != level);
    }

    /// The text of popup `level` at `pos`, or without `exact` the nearest one.
    pub fn popup_text_at(
        &self,
        level: usize,
        pos: gpui::Point<Pixels>,
        exact: bool,
    ) -> Option<PopupTextHit> {
        let outside = |at: Pixels, from: Pixels, to: Pixels| {
            f32::from(from - at).max(f32::from(at - to)).max(0.0)
        };
        let away = |t: &PopupTextTarget| {
            (
                outside(pos.y, t.bounds.top(), t.bounds.bottom()),
                outside(pos.x, t.bounds.left(), t.bounds.right()),
            )
        };
        let list = self.popup_text.borrow();
        let t = list
            .iter()
            .filter(|t| t.level == level && (!exact || away(t) <= (0.0, 3.0)))
            .min_by(|a, b| {
                away(a)
                    .partial_cmp(&away(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })?;
        // A line above or below still has a nearest character.
        let edge = px(0.5);
        let within = point(
            pos.x,
            pos.y.clamp(
                t.bounds.top(),
                (t.bounds.bottom() - edge).max(t.bounds.top()),
            ),
        );
        let (Ok(mut at) | Err(mut at)) = t.layout.index_for_position(within);
        at = at.min(t.text.len());
        while !t.text.is_char_boundary(at) {
            at -= 1;
        }
        let mut caret = at;
        if let Some(c) = t.text[at..].chars().next() {
            let next = at + c.len_utf8();
            if let (Some(a), Some(b)) = (
                t.layout.position_for_index(at),
                t.layout.position_for_index(next),
            ) && a.y == b.y
                && within.x > a.x + (b.x - a.x) / 2.0
            {
                caret = next;
            }
        }
        Some(PopupTextHit {
            row: t.row,
            part: t.part,
            text: t.text.clone(),
            at,
            caret,
            action: t.action,
            joined: t.joined,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn register_paragraph(
        &self,
        hitbox: Hitbox,
        bounds: Bounds<Pixels>,
        chapter_idx: usize,
        para_idx: usize,
        byte_offset: usize,
        text: SharedString,
        font_size: Pixels,
        line_height: Pixels,
        typeset: Arc<TypesetParagraph>,
        ruby_above: f32,
    ) {
        let mut list = self.reader.borrow_mut();
        if list.len() >= 128 {
            list.drain(..64);
        }
        list.push(ReaderHoverTarget::Paragraph {
            hitbox,
            bounds,
            chapter_idx,
            para_idx,
            byte_offset,
            text,
            font_size,
            line_height,
            typeset,
            ruby_above,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn register_vertical(
        &self,
        hitbox: Hitbox,
        bounds: Bounds<Pixels>,
        chapter_idx: usize,
        all_columns: Arc<Vec<Vec<VCellBase>>>,
        col_range: Range<usize>,
        font_size: f32,
        line_height: f32,
        margin_scale: f32,
        ruby_right: f32,
    ) {
        let mut list = self.reader.borrow_mut();
        list.retain(|t| !matches!(t, ReaderHoverTarget::VerticalPage { .. }));
        list.push(ReaderHoverTarget::VerticalPage {
            hitbox,
            bounds,
            chapter_idx,
            all_columns,
            col_range,
            font_size,
            line_height,
            margin_scale,
            ruby_right,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn register_popup_gloss(
        &self,
        bounds: Bounds<Pixels>,
        level: usize,
        text: String,
        text_layout: TextLayout,
        links: Vec<(Range<usize>, String)>,
        dict_idx: Option<usize>,
        is_example: bool,
    ) {
        let mut list = self.popup_gloss.borrow_mut();
        if list.len() >= 256 {
            list.drain(..128);
        }
        list.push(PopupGlossTarget {
            bounds,
            level,
            text,
            text_layout,
            links,
            dict_idx,
            is_example,
        });
    }

    /// Hit-test visible painted popup gloss lines (optionally restricted to one popup `level`).
    /// Returns the line text, char-boundary byte offset, and owning dictionary metadata if `pos`
    /// lands inside a character, or the cross-reference link query over a `?query=` link.
    pub(super) fn hit_popup_gloss(
        &self,
        level_filter: Option<usize>,
        pos: gpui::Point<Pixels>,
        allow_fallback_zero: bool,
    ) -> Option<PopupGlossHit> {
        let hit = self
            .popup_gloss
            .borrow()
            .iter()
            .rev()
            .find(|t| level_filter.is_none_or(|lv| t.level == lv) && t.bounds.contains(&pos))
            .cloned()?;
        let mut idx = match hit.text_layout.index_for_position(pos) {
            Ok(i) if i < hit.text.len() => i,
            _ if allow_fallback_zero && !hit.text.is_empty() => 0,
            _ => return None,
        };
        while idx > 0 && !hit.text.is_char_boundary(idx) {
            idx -= 1;
        }
        if let Some((_, word)) = hit.links.iter().find(|(r, _)| r.contains(&idx)) {
            return Some(PopupGlossHit {
                level: hit.level,
                text: word.clone(),
                byte_idx: 0,
                dict_idx: hit.dict_idx,
                is_explicit_link: true,
                is_example: false,
            });
        }
        Some(PopupGlossHit {
            level: hit.level,
            text: hit.text,
            byte_idx: idx,
            dict_idx: hit.dict_idx,
            is_explicit_link: false,
            is_example: hit.is_example,
        })
    }

    /// Look up whichever character is currently under `window.mouse_position()` when the lookup
    /// modifier key is pressed without moving the pointer.
    pub fn trigger_lookup_at_mouse(
        &self,
        app: &mut YeduApp,
        window: &Window,
        cx: &mut Context<YeduApp>,
    ) {
        let mouse_pos = window.mouse_position();

        if app.active_lookup.is_some()
            && let Some(hit) = self.hit_popup_gloss(None, mouse_pos, false)
        {
            app.open_child_popup(
                hit.level,
                &hit.text,
                hit.byte_idx,
                hit.dict_idx,
                hit.is_explicit_link,
                hit.is_example,
                mouse_pos,
                cx,
            );
            return;
        }

        let reader_hit = self
            .reader
            .borrow()
            .iter()
            .rev()
            .find(|t| match t {
                ReaderHoverTarget::Paragraph { hitbox, .. }
                | ReaderHoverTarget::VerticalPage { hitbox, .. }
                | ReaderHoverTarget::Comic { hitbox } => hitbox.is_hovered(window),
            })
            .cloned();

        match reader_hit {
            Some(ReaderHoverTarget::Comic { .. }) => {
                app.comic_lookup(mouse_pos, true, cx);
            }
            Some(ReaderHoverTarget::Paragraph {
                bounds,
                chapter_idx,
                para_idx,
                byte_offset,
                text,
                font_size,
                line_height,
                typeset,
                ruby_above,
                ..
            }) => {
                let local = point(mouse_pos.x - bounds.origin.x, mouse_pos.y - bounds.origin.y);
                if let Some(byte_idx) = typeset.char_start_at(local) {
                    app.note_pointer_on_text(mouse_pos);
                    app.trigger_reader_hover_lookup(
                        chapter_idx,
                        para_idx,
                        byte_offset,
                        byte_idx,
                        &text,
                        Bounds::new(mouse_pos, size(font_size, line_height)),
                        Some(LookupAnchor::horizontal(typeset, bounds, ruby_above)),
                        cx,
                    );
                }
            }
            Some(ReaderHoverTarget::VerticalPage {
                bounds,
                chapter_idx,
                all_columns,
                col_range,
                font_size,
                line_height,
                margin_scale,
                ruby_right,
                ..
            }) => {
                if let Some((cell, cell_rect)) = VerticalPageElement::hit_test(
                    &all_columns,
                    &col_range,
                    bounds,
                    mouse_pos,
                    font_size,
                    line_height,
                    margin_scale,
                ) && !(cell.spoiler
                    && !app
                        .reader_revealed_spoilers
                        .contains(&(chapter_idx, cell.para_idx)))
                    && let Some(byte_idx) = cell.byte_off
                    && let Some(text) = app
                        .store
                        .open_book
                        .as_ref()
                        .and_then(|b| b.chapters.get(chapter_idx))
                        .and_then(|c| c.paragraphs.get(cell.para_idx))
                        .cloned()
                {
                    app.note_pointer_on_text(mouse_pos);
                    app.trigger_reader_hover_lookup(
                        chapter_idx,
                        cell.para_idx,
                        0,
                        byte_idx,
                        &text,
                        cell_rect,
                        Some(LookupAnchor::vertical(
                            all_columns,
                            col_range,
                            bounds,
                            font_size,
                            line_height,
                            margin_scale,
                            ruby_right,
                        )),
                        cx,
                    );
                }
            }
            None => {}
        }
    }
}
