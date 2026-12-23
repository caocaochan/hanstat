//! Full GPUI Reader:
//! - Dynamic `ReaderChrome` across 11 built-in palettes
//! - 1-Page, 2-Page Spread (with spine gutter), Traditional `vertical-rl`, and Visual Novel modes
//! - Character-level `WrappedLine` Shift-hover Yomitan lookup anchored above/below the word
//! - Word-status underlines (`Off | Unknown | Anki status`) in the active reader theme's colours
//! - Slide-out `Ctrl+F` in-book search drawer with page highlights & Return-to-reading-place pill
//! - Slide-in Contents Drawer (`Chapters | Bookmarks | Passages`) & live Reading Stats popover

use crate::app::{
    AaTab, AboutTab, ActiveModal, PopupAnkiState, PopupEdges, PopupResizeDrag, ReaderContextMenu,
    ReaderLayoutMode, ReaderSelection, ReaderTranslation, Route, SettingsPage, WordKnownState,
    YeduApp, format_update_tag,
};
use crate::charts::progress_ring;
use crate::components::{
    ButtonVariant, button, divider_h, divider_v, pill_badge, pill_shell, section_bar,
    segmented_item, segmented_track, tip, toggle_switch,
};
use crate::dict_popup::{ActiveLookup, LookupModifier};
use crate::fonts::{
    ReaderFontSlot, active_body_slot, active_reader_font, active_reader_font_for_script,
    active_reader_weight, active_reader_weight_for_script, chosen_slot_font_name,
    default_font_for_slot, font_preview_sample, resolve_slot_gpui_font_for_script,
    slot_pref_for_script, weight_name,
};
use crate::gloss::{GlossLineKind, GlossPill, GlossSpan, GlossTone};
use crate::icons::{FONT_UI, Icon, icon};
use crate::motion;
use crate::popup_select::{PopupPiece, PopupTextHit, PopupTextPos, copied_text, selected_bytes};
use crate::reader_state::{
    ContentsTab, FuriganaMode, PageItem, PageSlice, WordHighlightMode, WordMark, compute_para_ruby,
    compute_word_marks, find_search_byte_ranges_for_lang, resolved_paragraph_gap,
};
use crate::search_panel::{MatchRects, SearchPanel};
use crate::store::{
    ChapterBlock, EmphasisSpan, InlineCssSpan, ParaAlign, ParaLink, RubySpan, fmt_duration, fmt_int,
};
use crate::theme::{
    READER_THEMES, ReaderTheme, ReaderThemeGpui, YeduTheme, hex, resolve_reader_theme, with_alpha,
};
use crate::typography::{
    StyledTextSpan, TypesetParagraph, TypographyOpts, typeset_paragraph_cached,
    typeset_paragraph_cached_styled,
};
use crate::vn::{VnGrouping, VnPlacement, VnSlideKind, VnStyle};
use gpui::{
    AnimationExt, AnyElement, App, AvailableSpace, Bounds, Context, CursorStyle, Decorations, Div,
    Element, ElementId, Entity, FontStyle, FontWeight, GlobalElementId, HighlightStyle, Hitbox,
    HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, ScrollDelta, ScrollWheelEvent, SharedString,
    Stateful, Style, StyledText, TextLayout, Window, WindowControlArea, WindowControls, div, fill,
    font, img, linear_color_stop, linear_gradient, point, prelude::*, px, size,
};
use hanstat::anki::Status;
use hanstat::reading_stats as rs;
use hanstat_reading_core::lang::{CountUnit, Lang};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct ReaderUnitLabels {
    short: &'static str,
    speed: &'static str,
    session_chip: &'static str,
    speed_chip: &'static str,
    chapter_chip: &'static str,
    book_chip: &'static str,
}

fn reader_unit_labels(lang: Lang) -> ReaderUnitLabels {
    match lang.spec().count_unit {
        CountUnit::Words => ReaderUnitLabels {
            short: "w",
            speed: "wpm",
            session_chip: "Session words",
            speed_chip: "Speed (wpm)",
            chapter_chip: "Ch. words",
            book_chip: "Book words",
        },
        CountUnit::Syllables => ReaderUnitLabels {
            short: "syl",
            speed: "spm",
            session_chip: "Session syl",
            speed_chip: "Speed (spm)",
            chapter_chip: "Ch. syl",
            book_chip: "Book syl",
        },
        CountUnit::Han | CountUnit::KanaKanji => ReaderUnitLabels {
            short: "ch",
            speed: "cpm",
            session_chip: "Session chars",
            speed_chip: "Speed (cpm)",
            chapter_chip: "Ch. chars",
            book_chip: "Book chars",
        },
    }
}

#[derive(Clone)]
enum LookupAnchorKind {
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
const BESIDE_BUBBLE: (f32, f32) = (330.0, 240.0);

/// Layout context used after a dictionary lookup returns its matched byte ranges so the
/// popup anchors to the full word's bounds (including ruby) and picks the right orientation.
#[derive(Clone)]
pub struct LookupAnchor(LookupAnchorKind);

impl LookupAnchor {
    fn horizontal(typeset: Arc<TypesetParagraph>, bounds: Bounds<Pixels>, ruby_above: f32) -> Self {
        Self(LookupAnchorKind::Horizontal {
            typeset,
            bounds,
            ruby_above,
        })
    }

    fn vertical(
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

fn union_bounds(rects: &[Bounds<Pixels>]) -> Bounds<Pixels> {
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
enum ReaderHoverTarget {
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
struct PopupGlossTarget {
    bounds: Bounds<Pixels>,
    level: usize,
    text: String,
    text_layout: TextLayout,
    /// Cross-reference links in `text`: over one, the link's word is
    /// looked up instead of the text from the pointer on.
    links: Vec<(Range<usize>, String)>,
    dict_idx: Option<usize>,
    is_example: bool,
}

/// A painted text of a popup, for selecting.
struct PopupTextTarget {
    bounds: Bounds<Pixels>,
    level: usize,
    row: usize,
    part: usize,
    text: SharedString,
    layout: TextLayout,
    action: bool,
    /// First and last part of the text it is a piece of.
    joined: Option<(usize, usize)>,
}

struct PopupGlossHit {
    level: usize,
    text: String,
    byte_idx: usize,
    dict_idx: Option<usize>,
    is_explicit_link: bool,
    is_example: bool,
}

/// Painted Reader text & popup-gloss hit targets for modifier-only (`Shift`/`Alt`/`Ctrl`) lookup.
///
/// GPUI dispatches `ModifiersChangedEvent` only along the focused element's ancestor dispatch path,
/// not to unfocused sibling elements like `ReaderParagraph` or `VerticalPageElement`. Registering
/// painted hitboxes here lets the root shell (`yedu-root`) trigger hover lookup immediately when
/// the modifier key is pressed without waiting for a `MouseMoveEvent`.
#[derive(Clone, Default)]
pub struct ReaderModifierLookupTargets {
    reader: Rc<RefCell<Vec<ReaderHoverTarget>>>,
    popup_gloss: Rc<RefCell<Vec<PopupGlossTarget>>>,
    popup_text: Rc<RefCell<Vec<PopupTextTarget>>>,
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

    fn clear_popup_gloss_level(&self, level: usize) {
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
    fn register_paragraph(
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
    fn register_vertical(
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
    fn register_popup_gloss(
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
    fn hit_popup_gloss(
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

#[derive(Clone)]
struct VCellBase {
    para_idx: usize,
    byte_off: Option<usize>,
    ch: char,
    mark: Option<Status>,
    /// Where the cell starts down its column, and its length, in cells
    /// (`row_step`): a grid (`pos` = index, `adv` = 1) for Chinese and Korean;
    /// Japanese compresses punctuation to half a cell and justifies columns.
    pos: f32,
    adv: f32,
    /// How far up the glyph moves, in cells: an opening bracket set in half a
    /// cell keeps its ink and drops its blank top half.
    shift: f32,
    /// Tate-chu-yoko: these characters (from `byte_off`) side by side in this
    /// cell instead of `ch` alone.
    tcy: Option<Arc<str>>,
    /// Part of a Latin run set sideways (turned a quarter clockwise, JLREQ
    /// 3.2.3 / CLREQ): `adv` is the letter's own advance, not a cell.
    sideways: bool,
    /// Part of a spoiler translation paragraph (e.g. DuChinese English): blurred
    /// until clicked, then rendered in muted ink with zero layout shift.
    spoiler: bool,
}

impl VCellBase {
    fn new(para_idx: usize, byte_off: Option<usize>, ch: char, mark: Option<Status>) -> Self {
        VCellBase {
            para_idx,
            byte_off,
            ch,
            mark,
            pos: 0.0,
            adv: 1.0,
            shift: 0.0,
            tcy: None,
            sideways: false,
            spoiler: false,
        }
    }

    /// This cell's box down the column: a full cell less the row gap, half
    /// of one, or a sideways letter's advance.
    fn box_h(&self, row_step: f32, cell_h: f32) -> f32 {
        if self.sideways {
            (self.adv * row_step).max(1.0)
        } else {
            (self.adv * row_step - (row_step - cell_h)).max(2.0)
        }
    }
}

/// Marks whose blank half may be squeezed in vertical text: closing marks
/// (JLREQ cl-02, cl-06, cl-07), opening brackets (cl-01), and middle dots (cl-05).
/// How much each gives is measured from where the font's vertical form puts its ink
/// ([`measure_vertical`]): the corner of the cell for mainland and Japanese
/// fonts, symmetric two-sided for centered Taiwan `，。` and `・`.
const V_CLOSE: &str = "、。，．」』）】〕〉》〙〗〟｠⦆”’］｝";
const V_OPEN: &str = "「『（【〔〈《〘〖〝｟⦅“‘［｛";
const V_CENTERED: &str = "・·";
/// `V_CLOSE.chars().count() + V_OPEN.chars().count() + V_CENTERED.chars().count()`.
const V_SQUEEZE_LEN: usize = 38;

/// Maps desktop [`Lang`] to shared [`hanstat_reading_core::typeset::ScriptLang`].
fn vertical_script_lang(lang: Lang) -> hanstat_reading_core::typeset::ScriptLang {
    match lang {
        Lang::Zh | Lang::En | Lang::De | Lang::Fr | Lang::Es => {
            hanstat_reading_core::typeset::ScriptLang::ZhHans
        }
        Lang::Ja => hanstat_reading_core::typeset::ScriptLang::Ja,
        Lang::Ko => hanstat_reading_core::typeset::ScriptLang::Ko,
    }
}

/// The reader's typography settings that shape vertical columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VerticalTypo {
    squeeze_punct: bool,
    latin_gap: bool,
    ko_breaks: crate::typography::KoBreaks,
    ko_indent: hanstat_reading_core::typeset::KoIndent,
    /// Advances of `' '..='~'` in thousandths of a cell (`row_step`), for
    /// Latin set sideways.
    latin_adv: [u16; 95],
    /// The squeezable blank `(left, right)` of each `V_CLOSE`, `V_OPEN`, then `V_CENTERED`
    /// mark's vertical form, in hundredths of a cell (0: none).
    punct_room: [(u8, u8); V_SQUEEZE_LEN],
}

impl Default for VerticalTypo {
    fn default() -> Self {
        let mut punct_room = [(0u8, 0u8); V_SQUEEZE_LEN];
        let close_n = V_CLOSE.chars().count();
        let open_n = V_OPEN.chars().count();
        for r in &mut punct_room[..close_n] {
            *r = (0, 50);
        }
        for r in &mut punct_room[close_n..close_n + open_n] {
            *r = (50, 0);
        }
        for r in &mut punct_room[close_n + open_n..] {
            *r = (25, 25);
        }
        Self {
            squeeze_punct: true,
            latin_gap: true,
            ko_breaks: crate::typography::KoBreaks::Auto,
            ko_indent: hanstat_reading_core::typeset::KoIndent::None,
            latin_adv: [500; 95],
            punct_room,
        }
    }
}

impl VerticalTypo {
    /// The reader's settings, with the font's measures from [`measure_vertical`].
    fn of(app: &YeduApp) -> Self {
        let def = Self::default();
        let (latin_adv, punct_room) = VERTICAL_MEASURES.with(|c| {
            c.borrow()
                .as_ref()
                .map_or((def.latin_adv, def.punct_room), |(_, a, p)| (*a, *p))
        });
        Self {
            squeeze_punct: app.reader_prefs.squeeze_punct,
            latin_gap: app.reader_prefs.latin_gap,
            ko_breaks: app.reader_prefs.ko_breaks,
            ko_indent: app.reader_prefs.ko_indent,
            latin_adv,
            punct_room,
        }
    }

    /// A sideways letter's advance in cells.
    fn latin(&self, ch: char) -> f32 {
        let cp = ch as usize;
        if (0x20..=0x7E).contains(&cp) {
            f32::from(self.latin_adv[cp - 0x20]) / 1000.0
        } else if ch.is_alphanumeric() {
            // Non-ASCII rotated Latin/Greek/Cyrillic (e.g. `é`, `ō`, `α`, `Я`): approximate lowercase advance.
            f32::from(self.latin_adv[b'n' as usize - 0x20]) / 1000.0
        } else {
            // Rotated symbols/dashes (`–`, `→`, `≤`, `«`, `－`, `＝`).
            0.85
        }
    }

    /// A mark's squeezable blank(s) in cells.
    fn punct(&self, ch: char) -> hanstat_reading_core::typeset::PunctClass {
        let close_n = V_CLOSE.chars().count();
        let open_n = V_OPEN.chars().count();
        let idx = if let Some(i) = V_CLOSE.chars().position(|c| c == ch) {
            i
        } else if let Some(i) = V_OPEN.chars().position(|c| c == ch) {
            close_n + i
        } else {
            let i = V_CENTERED.chars().position(|c| c == ch)?;
            close_n + open_n + i
        };
        let (l, r) = self.punct_room[idx];
        (l > 0 || r > 0).then(|| hanstat_reading_core::typeset::PunctRoom {
            left: f32::from(l) / 100.0,
            right: f32::from(r) / 100.0,
        })
    }
}

/// The last measured font: (family, weight, size × 10, language), Latin
/// advances and mark blanks.
type VerticalMeasures = (
    (SharedString, u16, u32, Lang),
    [u16; 95],
    [(u8, u8); V_SQUEEZE_LEN],
);

thread_local! {
    static VERTICAL_MEASURES: RefCell<Option<VerticalMeasures>> = const { RefCell::new(None) };
}

/// The runs vertical pages shape `text` with: the reader font and the
/// language's CJK fallbacks, with the font's vertical alternates (`vert`:
/// 、。， in the corner the font's region puts them, ー and 〜 turned, small
/// kana moved up) except on the presentation forms [`vertical_punct`]
/// already turned (﹁︵︱︙): they are vertical glyphs, and `vert` is only
/// for the horizontal ones.
fn vertical_text_runs(
    text: &str,
    family: &SharedString,
    weight: FontWeight,
    script: hanstat_reading_core::typeset::ScriptLang,
) -> Vec<gpui::TextRun> {
    let presentation = |c: char| ('\u{FE10}'..='\u{FE4F}').contains(&c);
    let mut runs: Vec<gpui::TextRun> = Vec::new();
    let mut last = None;
    for c in text.chars() {
        let p = presentation(c);
        match runs.last_mut() {
            Some(run) if last == Some(p) => run.len += c.len_utf8(),
            _ => {
                let mut f = font(family.clone());
                f.weight = weight;
                f.fallbacks = Some(crate::icons::cjk_fallbacks_for(script));
                if !p {
                    f.features = gpui::FontFeatures(std::sync::Arc::new(vec![("vert".into(), 1)]));
                }
                runs.push(gpui::TextRun {
                    len: c.len_utf8(),
                    font: f,
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
            }
        }
        last = Some(p);
    }
    runs
}

/// Measures the reader font for vertical pages, once per font and size: the
/// advances of `' '..='~'` (Latin set sideways) and the blank each squeezable
/// mark's vertical form leaves, placed in its cell as the page paints it.
fn measure_vertical(
    family: &SharedString,
    weight: FontWeight,
    font_size: f32,
    row_step: f32,
    lang: Lang,
    window: &Window,
) {
    let key = (
        family.clone(),
        weight.0.round() as u16,
        (font_size * 10.0).round() as u32,
        lang,
    );
    if VERTICAL_MEASURES.with(|c| c.borrow().as_ref().is_some_and(|(k, _, _)| *k == key)) {
        return;
    }
    let row_step = row_step.max(1.0);
    let mut f = font(family.clone());
    f.weight = weight;
    let ts = window.text_system();
    let id = ts.resolve_font(&f);
    let mut latin = [500u16; 95];
    for (i, slot) in latin.iter_mut().enumerate() {
        let ch = char::from(0x20 + i as u8);
        if let Ok(a) = ts.advance(id, px(font_size), ch) {
            *slot = ((f32::from(a.width) / row_step) * 1000.0).round() as u16;
        }
    }

    // The marks shaped as the page shapes them, one run each.
    let close_n = V_CLOSE.chars().count();
    let open_n = V_OPEN.chars().count();
    let marks: Vec<char> = V_CLOSE
        .chars()
        .chain(V_OPEN.chars())
        .chain(V_CENTERED.chars())
        .collect();
    let text: String = marks.iter().map(|&c| vertical_punct_for(c, lang)).collect();
    let runs = vertical_text_runs(&text, family, weight, vertical_script_lang(lang));
    let shaped = ts.shape_line(SharedString::from(text.clone()), px(font_size), &runs, None);
    // Ink extent (top, bottom) per mark, y down from the baseline.
    let starts: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    let mut ink = vec![(f32::INFINITY, f32::NEG_INFINITY); marks.len()];
    for r in &shaped.runs {
        for g in &r.glyphs {
            let k = starts.partition_point(|&b| b <= g.index).saturating_sub(1);
            if let Ok(b) = ts.glyph_typographic_bounds(r.font_id, px(font_size), g.id) {
                let gy = f32::from(g.position.y);
                let top = gy - f32::from(b.origin.y + b.size.height);
                let bottom = gy - f32::from(b.origin.y);
                ink[k].0 = ink[k].0.min(top);
                ink[k].1 = ink[k].1.max(bottom);
            }
        }
    }
    // As painted: a full cell `row_step - 2` high, the line box centred in it.
    let ascent = f32::from(shaped.ascent);
    let descent = f32::from(shaped.descent);
    let baseline = ((row_step - 2.0).max(2.0) - ascent - descent) * 0.5 + ascent;
    let mut rooms = [(0u8, 0u8); V_SQUEEZE_LEN];
    for (k, room) in rooms.iter_mut().enumerate() {
        let (top, bottom) = ink[k];
        if !top.is_finite() {
            continue;
        }
        let (top, bottom) = ((baseline + top) / row_step, (baseline + bottom) / row_step);
        if k >= close_n + open_n {
            // Centered mark (`・`, `·`)
            let l = top.max(0.0);
            let r = (1.0 - bottom).max(0.0);
            if l >= 0.18 && r >= 0.18 && (bottom - top) <= 0.64 {
                *room = (
                    (l.min(0.25) * 100.0).round() as u8,
                    (r.min(0.25) * 100.0).round() as u8,
                );
            }
        } else if k >= close_n {
            // Opening bracket
            if top >= 0.42 {
                let b = top.min(0.5);
                if b > 0.2 {
                    *room = ((b * 100.0).round() as u8, 0);
                }
            }
        } else if bottom <= 0.58 {
            // Closing mark
            let b = (1.0 - bottom).min(0.5);
            if b > 0.2 {
                *room = (0, (b * 100.0).round() as u8);
            }
        } else if matches!(marks[k], '，' | '。' | '、') {
            // Centered Traditional `，。、`: symmetric two-sided 0.25 em blanks.
            let l = top.max(0.0);
            let r = (1.0 - bottom).max(0.0);
            if l >= 0.18 && r >= 0.18 && (bottom - top) <= 0.64 {
                *room = (
                    (l.min(0.25) * 100.0).round() as u8,
                    (r.min(0.25) * 100.0).round() as u8,
                );
            }
        }
    }
    VERTICAL_MEASURES.with(|c| *c.borrow_mut() = Some((key, latin, rooms)));
}

/// Sets one paragraph's cells into columns `cap` cells long with the shared
/// composer (`hanstat_reading_core::typeset`, as horizontal text and Android):
/// kinsoku, optimal breaks, adjacent punctuation set in half a cell (JLREQ
/// 3.1.4), an opening bracket heading a turned column drops its blank half
/// (天付き), columns justified to the foot but the last, `keep` cell ranges
/// (ruby bases) unbroken. The first column starts `hang` cells from the
/// others (negative: hanging); every column starts `lead` cells down.
#[allow(clippy::too_many_arguments)]
fn compose_columns(
    body: &[VCellBase],
    cap: f32,
    hang: f32,
    lead: f32,
    align: ParaAlign,
    lang: Lang,
    typo: VerticalTypo,
    keep: &[Range<usize>],
) -> Vec<Vec<VCellBase>> {
    let korean = lang.is_ko();
    use hanstat_reading_core::typeset as ts;
    // Cells in hundredths, so the composer's pixel tolerances stay small.
    const U: f32 = 100.0;
    let squeeze = typo.squeeze_punct;
    let cells: Vec<ts::Cell> = body
        .iter()
        .map(|c| ts::Cell {
            // Upright cells (tate-chu-yoko, a lone letter) break and space
            // as ideographs.
            ch: if c.tcy.is_some() || (!c.sideways && c.ch.is_ascii_alphanumeric()) {
                '一'
            } else {
                c.ch
            },
            w: if c.sideways {
                typo.latin(c.ch) * U
            } else if c.tcy.is_none() && matches!(c.ch, '—' | '―' | '─') {
                // Seamless vertical dash joining: `row_step ≈ 1.16 * fs`, so 0.86 cells ≈ 1.00em
                // lets consecutive `——` / `――` touch without a hairline gap.
                0.86 * U
            } else {
                U
            },
            em: U,
            punct: (squeeze && c.tcy.is_none() && !c.sideways)
                .then(|| {
                    typo.punct(c.ch).map(|r| ts::PunctRoom {
                        left: r.left * U,
                        right: r.right * U,
                    })
                })
                .flatten(),
        })
        .collect();
    let out = ts::compose(
        &cells,
        cap * U,
        hang.max(-lead) * U,
        U,
        ts::Opts {
            korean: korean.then_some(typo.ko_breaks),
            japanese: lang.is_ja(),
            latin: None,
            squeeze_punct: squeeze,
            // A quarter cell between ideographs and sideways Latin.
            latin_gap: typo.latin_gap,
            justify: true,
            align: match align {
                ParaAlign::Start => ts::Align::Start,
                ParaAlign::Center => ts::Align::Center,
                ParaAlign::End => ts::Align::End,
            },
        },
        keep,
    );
    out.lines
        .iter()
        .map(|line| {
            (line.start..line.end)
                .map(|i| {
                    let fit = &out.fits[i];
                    let mut c = body[i].clone();
                    c.pos = lead + (fit.x + fit.sq_l) / U;
                    c.adv = (cells[i].w - fit.sq_l - fit.sq_r) / U;
                    c.shift = fit.sq_l / U;
                    c
                })
                .collect()
        })
        .collect()
}

/// A paragraph's cells for vertical setting: runs set across (the book's
/// own `text-combine-upright`, then the shared rule's short numbers and `!?`)
/// merged into one upright cell, Latin runs marked sideways
/// (`typeset::vertical_runs`, as on Android).
fn upright_and_sideways(
    raw: Vec<VCellBase>,
    para: &str,
    book_tcy: &[Range<usize>],
) -> Vec<VCellBase> {
    use hanstat_reading_core::typeset::{VerticalRun, vertical_runs};
    let tcy = tcy_runs(para, book_tcy);
    let chars: Vec<char> = para.chars().collect();
    let bytes: Vec<usize> = para.char_indices().map(|(b, _)| b).collect();
    let byte_at = |i: usize| bytes.get(i).copied().unwrap_or(para.len());
    let sideways: Vec<Range<usize>> = vertical_runs(&chars)
        .into_iter()
        .filter(|(_, k)| *k == VerticalRun::Sideways)
        .map(|(r, _)| byte_at(r.start)..byte_at(r.end))
        .filter(|r| !tcy.iter().any(|t| t.start < r.end && r.start < t.end))
        .collect();
    let mut body = Vec::with_capacity(raw.len());
    let mut k = 0;
    while k < raw.len() {
        let b = raw[k].byte_off.unwrap_or(0);
        if let Some(r) = tcy.iter().find(|r| r.start == b) {
            let mut cell = raw[k].clone();
            cell.tcy = Some(Arc::from(&para[r.start..r.end]));
            while k < raw.len() && raw[k].byte_off.is_some_and(|o| o < r.end) {
                k += 1;
            }
            body.push(cell);
        } else {
            let mut cell = raw[k].clone();
            cell.sideways = raw[k]
                .byte_off
                .is_some_and(|b| sideways.iter().any(|r| r.start <= b && b < r.end));
            body.push(cell);
            k += 1;
        }
    }
    body
}

/// Tate-chu-yoko runs of a paragraph (byte ranges): the book's own
/// (`text-combine-upright`, 縦中横, up to four characters), then the shared
/// rule's (`typeset::vertical_runs`: two half-width digits, or `!?`).
fn tcy_runs(text: &str, book: &[Range<usize>]) -> Vec<Range<usize>> {
    use hanstat_reading_core::typeset::{VerticalRun, vertical_runs};
    let mut out: Vec<Range<usize>> = book
        .iter()
        .filter(|r| {
            text.get(r.start..r.end)
                .is_some_and(|t| t.chars().count() <= 4)
        })
        .cloned()
        .collect();
    let chars: Vec<char> = text.chars().collect();
    let bytes: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    let byte_at = |i: usize| bytes.get(i).copied().unwrap_or(text.len());
    for (r, kind) in vertical_runs(&chars) {
        let (start, end) = (byte_at(r.start), byte_at(r.end));
        if kind == VerticalRun::Across && !out.iter().any(|o| o.start < end && start < o.end) {
            out.push(start..end);
        }
    }
    out.sort_by_key(|r| r.start);
    out
}

#[derive(Clone, PartialEq, Eq)]
struct VerticalCacheKey {
    book_id: String,
    ch_idx: usize,
    col_chars: usize,
    cols_per_page: usize,
    highlight_mode: u8,
    lang: Lang,
    knowledge_len: usize,
    user_names_len: usize,
    match_forms: bool,
    word_mark_rev: u64,
    typo: VerticalTypo,
}

type VerticalColsCacheEntry = (VerticalCacheKey, Arc<Vec<Vec<VCellBase>>>);

thread_local! {
    static VERTICAL_COLS_CACHE: std::cell::RefCell<Option<VerticalColsCacheEntry>> =
        const { std::cell::RefCell::new(None) };
}

/// The width left of the last of `cols` columns on a vertical page of
/// `cols_per_page`, when the End of Book card fits there.
fn vertical_end_room(cols: usize, cols_per_page: usize, col_step: f32) -> Option<f32> {
    let used = match cols % cols_per_page.max(1) {
        0 if cols > 0 => cols_per_page,
        n => n,
    };
    let room = cols_per_page.saturating_sub(used) as f32 * col_step;
    (room >= 300.0).then_some(room)
}

/// The `para_idx` of a heading's cells in vertical pages: no paragraph, so
/// nothing to look up or highlight.
const VERT_HEADING: usize = usize::MAX;
const VERT_RULE: usize = usize::MAX - 1;
const VERT_IMAGE: usize = usize::MAX - 2;

#[allow(clippy::too_many_arguments)]
fn cached_vertical_columns(
    book_id: &str,
    ch_idx: usize,
    chapter: &crate::store::ChapterView,
    col_chars: usize,
    cols_per_page: usize,
    knowledge: Option<&hanstat::anki::Knowledge>,
    user_names: &std::collections::HashSet<String>,
    highlight_mode: WordHighlightMode,
    lang: Lang,
    match_forms: bool,
    typo: VerticalTypo,
) -> Arc<Vec<Vec<VCellBase>>> {
    let mode_u8 = match highlight_mode {
        WordHighlightMode::Off => 0,
        WordHighlightMode::UnknownOnly => 1,
        WordHighlightMode::ByAnkiStatus => 2,
    };
    let key = VerticalCacheKey {
        book_id: book_id.to_owned(),
        ch_idx,
        col_chars,
        cols_per_page,
        highlight_mode: mode_u8,
        lang,
        knowledge_len: knowledge.map_or(0, |k| k.words.len()),
        user_names_len: user_names.len(),
        match_forms,
        word_mark_rev: crate::reader_state::word_mark_cache_rev(),
        typo,
    };
    if let Some(hit) = VERTICAL_COLS_CACHE.with(|c| {
        c.borrow()
            .as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| Arc::clone(v))
    }) {
        return hit;
    }

    let blank = |para_idx: usize| VCellBase::new(para_idx, None, '\u{3000}', None);
    // One paragraph's cells, word marks included (skipped for spoiler translations).
    let para_cells = |p_idx: usize, para: &str, is_spoiler: bool| -> Vec<VCellBase> {
        let marks = if !is_spoiler && let Some(k) = knowledge {
            // Word marks follow the book's own text (the 简/繁 switch keeps byte offsets).
            compute_word_marks(
                chapter.original_text(p_idx, 0, para),
                k,
                user_names,
                highlight_mode,
                lang,
                match_forms,
            )
        } else {
            Arc::new(Vec::new())
        };
        let mut out = Vec::with_capacity(para.len() / 3 + 2);
        let mut mark_cursor = 0usize;
        for (boff, ch) in para.char_indices() {
            while mark_cursor < marks.len() && marks[mark_cursor].byte_range.end <= boff {
                mark_cursor += 1;
            }
            let mark = marks
                .get(mark_cursor)
                .filter(|m| boff >= m.byte_range.start && boff < m.byte_range.end)
                .map(|m| m.status);
            let mut cell = VCellBase::new(p_idx, Some(boff), ch, mark);
            cell.spoiler = is_spoiler;
            out.push(cell);
        }
        out
    };

    // Unified vertical layout across all languages (JA, ZH, KO): walks `chapter.blocks`
    // so Chinese & Korean also keep headings, page breaks, alignment, margins, exact
    // indents (no 4 em ZH double-indent or 2 em KO indent), word-break, and ruby `keep`.
    let mut all_columns: Vec<Vec<VCellBase>> = Vec::new();
    let per_page = cols_per_page.max(1);
    let to_page_start = |cols: &mut Vec<Vec<VCellBase>>| {
        while !cols.len().is_multiple_of(per_page) {
            cols.push(Vec::new());
        }
    };
    for (bi, blk) in chapter.blocks.iter().enumerate() {
        if !all_columns.is_empty() && chapter.page_breaks.binary_search(&bi).is_ok() {
            to_page_start(&mut all_columns);
        }
        match blk {
            ChapterBlock::Heading { text, start_em, .. } => {
                let text = text.trim();
                if text.is_empty() {
                    continue;
                }
                let down = if *start_em > 0.0 {
                    (start_em.round() as usize).min(col_chars / 2)
                } else {
                    3
                };
                if !all_columns.len().is_multiple_of(per_page) {
                    all_columns.push(Vec::new());
                }
                let raw: Vec<VCellBase> = text
                    .char_indices()
                    .filter(|&(_, ch)| ch != '\n')
                    .map(|(boff, ch)| VCellBase::new(VERT_HEADING, Some(boff), ch, None))
                    .collect();
                let body = upright_and_sideways(raw, text, &[]);
                let cap = col_chars.saturating_sub(down).max(4) as f32;
                let mut h_cols = compose_columns(
                    &body,
                    cap,
                    0.0,
                    down as f32,
                    ParaAlign::Start,
                    lang,
                    typo,
                    &[],
                );
                for col in &mut h_cols {
                    for c in col.iter_mut() {
                        c.byte_off = None;
                    }
                    let mut padded: Vec<VCellBase> = (0..down)
                        .map(|i| {
                            let mut b = blank(VERT_HEADING);
                            b.pos = i as f32;
                            b
                        })
                        .collect();
                    padded.append(col);
                    *col = padded;
                }
                all_columns.extend(h_cols);
                all_columns.push(Vec::new());
            }
            ChapterBlock::Paragraph {
                para_idx, spoiler, ..
            } => {
                let Some(para) = chapter.paragraphs.get(*para_idx) else {
                    continue;
                };
                let lay = chapter.layout_of(*para_idx);
                let indent_f = if *spoiler {
                    0.0
                } else {
                    match lang {
                        Lang::Ja => chapter.ja_indent_em(*para_idx),
                        Lang::Ko => chapter.ko_indent_em(*para_idx, typo.ko_indent),
                        Lang::Zh => chapter.zh_indent_em(*para_idx),
                        Lang::En | Lang::De | Lang::Fr | Lang::Es => lay.indent_em,
                    }
                };
                let indent = indent_f.round() as isize;
                let start = lay.start_em.round().max(0.0) as usize;
                let end = lay.end_em.round().max(0.0) as usize;
                let cap = col_chars.saturating_sub(start + end).max(4) as f32;
                let mut body: Vec<VCellBase> = (0..indent.max(0))
                    .map(|_| {
                        let mut b = blank(*para_idx);
                        b.spoiler = *spoiler;
                        b
                    })
                    .collect();
                body.extend(upright_and_sideways(
                    para_cells(*para_idx, para, *spoiler),
                    para,
                    &lay.tcy,
                ));
                // Ruby bases of more than one cell stay in one column (JLREQ §3.3.6;
                // jukugo-ruby / long bases split per §3.3.7 when longer than half a column).
                let mut keep: Vec<Range<usize>> = lay
                    .ruby
                    .iter()
                    .filter_map(|r| {
                        let inside = |c: &VCellBase| {
                            c.byte_off
                                .is_some_and(|b| r.bytes.start <= b && b < r.bytes.end)
                        };
                        let s = body.iter().position(inside)?;
                        let e = s + body[s..].iter().take_while(|c| inside(c)).count();
                        (e - s > 1).then_some(s..e)
                    })
                    .collect();
                // Keep sup/sub attached to its preceding base cell (KLREQ §7.1.4 #6).
                for sp in lay.css_spans.iter().filter(|s| s.valign != 0) {
                    if let Some(s) = body.iter().position(|c| {
                        c.byte_off
                            .is_some_and(|b| sp.bytes.start <= b && b < sp.bytes.end)
                    }) {
                        let e = s + body[s..]
                            .iter()
                            .take_while(|c| {
                                c.byte_off
                                    .is_some_and(|b| sp.bytes.start <= b && b < sp.bytes.end)
                            })
                            .count();
                        let bind_s = s.saturating_sub(1);
                        if e - bind_s > 1 {
                            keep.push(bind_s..e);
                        }
                    }
                }
                let para_typo = match lay.word_break {
                    Some(hanstat_reading_core::style::WordBreak::KeepAll) => VerticalTypo {
                        ko_breaks: crate::typography::KoBreaks::Words,
                        ..typo
                    },
                    Some(hanstat_reading_core::style::WordBreak::BreakAll) => VerticalTypo {
                        ko_breaks: crate::typography::KoBreaks::Syllables,
                        ..typo
                    },
                    _ => typo,
                };
                all_columns.extend(compose_columns(
                    &body,
                    cap,
                    indent.min(0) as f32,
                    start as f32,
                    lay.align,
                    lang,
                    para_typo,
                    &keep,
                ));
            }
            ChapterBlock::Rule => {
                // Dedicated vertical divider column (block index stored in `byte_off`).
                let mut cell = VCellBase::new(VERT_RULE, Some(bi), '│', None);
                cell.pos = 0.0;
                all_columns.push(vec![cell]);
            }
            ChapterBlock::Image { fit_page, .. } => {
                // Reserve a clean column span (or whole page for full-page illustrations)
                // with a marker cell storing block index `bi` in `byte_off`.
                let span_cols = if *fit_page {
                    to_page_start(&mut all_columns);
                    per_page
                } else {
                    (per_page / 2).clamp(3, per_page)
                };
                if !*fit_page && !all_columns.is_empty() {
                    let rem = per_page - (all_columns.len() % per_page);
                    if rem < span_cols {
                        to_page_start(&mut all_columns);
                    }
                }
                let mut marker = VCellBase::new(VERT_IMAGE, Some(bi), '□', None);
                marker.pos = span_cols as f32; // stash allocated column span in `pos`
                all_columns.push(vec![marker]);
                for _ in 1..span_cols {
                    all_columns.push(Vec::new());
                }
            }
        }
    }

    let arc = Arc::new(all_columns);
    VERTICAL_COLS_CACHE.with(|c| {
        *c.borrow_mut() = Some((key, Arc::clone(&arc)));
    });
    arc
}

/// The earlier vocabulary this book is shown with, if any.
fn then<'a>(app: &'a YeduApp, book: &str) -> Option<&'a crate::reader_state::ReaderThen> {
    app.reader_then.as_ref().filter(|t| t.book == book)
}

pub fn render_reader(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Div {
    let rth_owned = app.effective_reader_theme();
    let rth = &rth_owned;
    let app_th = YeduTheme::for_reader_theme(rth, app.store.settings.text_scale());
    let reduce = app.reduce_motion;

    let viewport = window.viewport_size();
    app.ensure_reader_pages(viewport);
    if app.reader_layout == ReaderLayoutMode::VisualNovel {
        app.ensure_vn_slides();
        app.prepare_vn_art(cx);
        if app.reader_aa_open {
            app.prepare_vn_previews(cx);
        }
    }

    let Some(mut open) = app.store.open_book.clone() else {
        return div()
            .flex_1()
            .size_full()
            .bg(rth.desk())
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .p(px(28.0))
                    .rounded(px(14.0))
                    .bg(rth.page())
                    .border_1()
                    .border_color(rth.border())
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(gpui::rems(1.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rth.text())
                            .child("No book open in the Reader"),
                    )
                    .child(
                        button(
                            "reader-empty-home",
                            "Return to Home",
                            Some(Icon::ArrowLeft),
                            ButtonVariant::Primary,
                            false,
                            &app_th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.navigate(Route::Home, cx);
                        })),
                    ),
            );
    };

    let ch_idx = open
        .current_chapter
        .min(open.chapters.len().saturating_sub(1));
    let total_chapters = open.chapters.len().max(1);
    let pages = Arc::clone(&app.reader_pages_cache);

    let total_pages = match app.reader_layout {
        ReaderLayoutMode::VisualNovel => app.vn_slides_cache.len().max(1),
        ReaderLayoutMode::Vertical => {
            let vh = f32::from(viewport.height).max(520.0);
            let mscale = app.reader_prefs.margins.clamp(0.6, 1.6);
            let pad_x = (40.0 * mscale).round();
            let pad_y = (22.0 * mscale).round();
            let col_chars = (((vh - 140.0 - pad_y * 2.0) / (app.reader_font_size * 1.12)).floor()
                as usize)
                .clamp(12, 48);
            let knowledge = app.knowledge_of(open.lang).map(|k| &**k);
            let (cell_w, _, row_step, col_gap) =
                VerticalPageElement::cell_metrics(app.reader_font_size, app.reader_line_height);
            let (knowledge, highlight_mode) = match then(app, &open.id) {
                Some(t) => (Some(&*t.knowledge), WordHighlightMode::UnknownOnly),
                None => (knowledge, app.reader_word_highlights),
            };
            measure_vertical(
                &SharedString::from(active_reader_font(
                    &app.reader_prefs,
                    &app.reader_fonts,
                    open.lang,
                )),
                FontWeight(
                    active_reader_weight(&app.reader_prefs, &app.reader_fonts, open.lang) as f32,
                ),
                app.reader_font_size,
                row_step,
                open.lang,
                window,
            );
            let col_step = (cell_w + col_gap).max(16.0);
            let avail_w =
                ((f32::from(viewport.width) - 120.0).min(1220.0) - pad_x * 2.0).max(200.0);
            let cols_per_page = (avail_w / col_step).floor().max(4.0) as usize;
            let all_cols = cached_vertical_columns(
                &open.id,
                ch_idx,
                &open.chapters[ch_idx],
                col_chars,
                cols_per_page,
                knowledge,
                &app.reader_names(open.lang),
                highlight_mode,
                open.lang,
                app.store.known.match_word_forms,
                VerticalTypo::of(app),
            );
            let cols = all_cols.len();
            let mut v_total = cols.div_ceil(cols_per_page).max(1);
            // The End of Book card goes left of the last column; with no room
            // there, the book gets an end page of its own.
            if ch_idx + 1 >= total_chapters
                && vertical_end_room(cols, cols_per_page, col_step).is_none()
            {
                v_total += 1;
            }
            app.last_vertical_key = Some((open.id.clone(), ch_idx));
            app.last_vertical_total_pages = v_total;
            app.last_vertical_para_pages.clear();
            app.last_vertical_para_byte_pages.clear();
            let mut seen_para: Option<usize> = None;
            for (ci, col) in all_cols.iter().enumerate() {
                let pg = ci / cols_per_page;
                for cell in col.iter().filter(|c| {
                    c.para_idx != VERT_HEADING
                        && c.para_idx != VERT_RULE
                        && c.para_idx != VERT_IMAGE
                }) {
                    if seen_para != Some(cell.para_idx) {
                        seen_para = Some(cell.para_idx);
                        app.last_vertical_para_pages.push((cell.para_idx, pg));
                    }
                    if let Some(cb) = VerticalPageElement::cell_byte_range(cell) {
                        if let Some((lp, lr, lpg)) = app.last_vertical_para_byte_pages.last_mut()
                            && *lp == cell.para_idx
                            && *lpg == pg
                        {
                            lr.start = lr.start.min(cb.start);
                            lr.end = lr.end.max(cb.end);
                        } else {
                            app.last_vertical_para_byte_pages
                                .push((cell.para_idx, cb, pg));
                        }
                    }
                }
            }
            if let Some(restore_off) = open.pending_restore_offset
                && app.reader_pending_search_jump.is_none()
            {
                let (p_idx, b_off) =
                    open.chapters[ch_idx].para_and_byte_for_utf16(restore_off as u32);
                app.reader_pending_search_jump = Some(crate::app::PendingSearchJump {
                    chapter: ch_idx,
                    para_idx: p_idx,
                    byte_offset: b_off,
                });
                if let Some(ob) = &mut app.store.open_book {
                    ob.pending_restore_offset = None;
                }
                open.pending_restore_offset = None;
            }
            if let Some(jump) = app.reader_pending_search_jump
                && jump.chapter == ch_idx
            {
                app.reader_pending_search_jump = None;
                let mut fallback_col: Option<usize> = None;
                let mut exact_col: Option<usize> = None;
                for (ci, col) in all_cols.iter().enumerate() {
                    for cell in col {
                        if cell.para_idx == jump.para_idx {
                            if fallback_col.is_none() {
                                fallback_col = Some(ci);
                            }
                            if cell.byte_off.is_some_and(|b| b >= jump.byte_offset) {
                                exact_col = Some(ci);
                                break;
                            }
                        }
                    }
                    if exact_col.is_some() {
                        break;
                    }
                }
                let target_page = exact_col.or(fallback_col).unwrap_or(0) / cols_per_page;
                if let Some(ob) = &mut app.store.open_book {
                    ob.current_page = target_page;
                }
                open.current_page = target_page;
            }
            v_total
        }
        ReaderLayoutMode::ContinuousScroll => 1,
        ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => pages.len().max(1),
    };

    let page_idx = if open.current_page >= total_pages {
        let last = if app.reader_layout == ReaderLayoutMode::TwoPageSpread && total_pages >= 2 {
            total_pages - 1 - ((total_pages - 1) % 2)
        } else {
            total_pages - 1
        };
        if let Some(ob) = &mut app.store.open_book {
            ob.current_page = last;
        }
        open.current_page = last;
        app.save_reading_position();
        last
    } else {
        open.current_page
    };

    let chapter = &open.chapters[ch_idx];
    let is_bookmarked = app.bookmarks.is_bookmarked(&open.id, ch_idx);

    let book_total_chars: u64 = open.book_total_chars().max(1);
    let chars_before_chapter: u64 = open.chars_before_chapter(ch_idx);
    let ch_total_chars: u64 = match app.reader_layout {
        ReaderLayoutMode::VisualNovel => app
            .vn_slides_cache
            .last()
            .map(|s| s.chars_before + s.chars_on_slide)
            .filter(|&n| n > 0)
            .unwrap_or(chapter.char_count as u64),
        ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => pages
            .last()
            .map(|p| p.chars_before + p.chars_on_page)
            .filter(|&n| n > 0)
            .unwrap_or(chapter.char_count as u64),
        _ => chapter.char_count as u64,
    }
    .max(1);
    let last_visible_page = if app.reader_layout == ReaderLayoutMode::TwoPageSpread {
        (page_idx + 1).min(total_pages - 1)
    } else {
        page_idx
    };
    let ch_through_chars: u64 = match app.reader_layout {
        ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => pages
            .get(last_visible_page)
            .map(|p| p.chars_before + p.chars_on_page)
            .unwrap_or(ch_total_chars),
        ReaderLayoutMode::VisualNovel => app
            .vn_slides_cache
            .get(last_visible_page)
            .map(|s| s.chars_before + s.chars_on_slide)
            .unwrap_or(ch_total_chars),
        ReaderLayoutMode::ContinuousScroll => {
            if let Some((_, ls)) = &app.reader_scroll_list {
                let top_item = ls.logical_scroll_top().item_ix;
                let block_ix = top_item.saturating_sub(1);
                let mut through = 0u64;
                for b in chapter.blocks.iter().take(block_ix + 6) {
                    if let crate::store::ChapterBlock::Paragraph { para_idx, .. } = b
                        && let Some(p) = chapter.paragraphs.get(*para_idx)
                    {
                        through += p.chars().count() as u64;
                    }
                }
                if top_item + 2 >= ls.item_count() {
                    ch_total_chars
                } else {
                    through.min(ch_total_chars)
                }
            } else {
                0
            }
        }
        _ => ((last_visible_page as u64 + 1) * ch_total_chars) / (total_pages as u64),
    }
    .min(ch_total_chars);

    let ch_rem_chars = ch_total_chars.saturating_sub(ch_through_chars);
    let book_through_chars = (chars_before_chapter + ch_through_chars).min(book_total_chars);
    let book_rem_chars = book_total_chars.saturating_sub(book_through_chars);
    let book_pct = (book_through_chars as f64 / book_total_chars as f64) * 100.0;
    let ch_pct = (ch_through_chars as f64 / ch_total_chars as f64) * 100.0;

    let cpm = app
        .store
        .settings
        .effective_cpm_of(open.lang, rs::measured_now_of(open.lang));
    let ch_secs_left = (ch_rem_chars as f64 / cpm) * 60.0;
    let book_secs_left = (book_rem_chars as f64 / cpm) * 60.0;

    let linux_csd = cfg!(target_os = "linux")
        && matches!(window.window_decorations(), Decorations::Client { .. });
    let any_reader_overlay = app.reader_contents_open
        || app.reader_search_open
        || app.reader_stats_open
        || app.reader_aa_open
        || app.reader_tts_open
        || app.reader_more_open;
    let show_top_bar =
        !app.reader_prefs.autohide_bar || app.reader_bar_hovered || any_reader_overlay;

    let top_bar = show_top_bar.then(|| {
        render_reader_bar(
            app,
            &open.title,
            window.viewport_size().width,
            book_pct as f32,
            is_bookmarked,
            window.is_fullscreen(),
            window.is_maximized(),
            linux_csd,
            window.window_controls(),
            rth,
            &app_th,
            cx,
        )
    });
    let scroll_list_state = if app.reader_layout == ReaderLayoutMode::ContinuousScroll {
        let item_count = chapter.blocks.len() + 2; // 0: chapter title, 1..=N: blocks, N+1: prev/next footer
        let key = (open.id.clone(), ch_idx, item_count);
        let needs_new = app
            .reader_scroll_list
            .as_ref()
            .is_none_or(|(k, _)| *k != key);
        if needs_new {
            let state = gpui::ListState::new(item_count, gpui::ListAlignment::Top, px(360.0));
            app.reader_scroll_list = Some((key, state));
        }
        if let Some(restore_off) = open.pending_restore_offset
            && app.reader_pending_search_jump.is_none()
        {
            let (p_idx, b_off) = chapter.para_and_byte_for_utf16(restore_off as u32);
            app.reader_pending_search_jump = Some(crate::app::PendingSearchJump {
                chapter: ch_idx,
                para_idx: p_idx,
                byte_offset: b_off,
            });
            if let Some(ob) = &mut app.store.open_book {
                ob.pending_restore_offset = None;
            }
            open.pending_restore_offset = None;
        }
        if let Some(jump) = app.reader_pending_search_jump
            && jump.chapter == ch_idx
        {
            app.reader_pending_search_jump = None;
            if let Some(block_ix) = chapter.blocks.iter().position(|blk| {
                matches!(
                    blk,
                    crate::store::ChapterBlock::Paragraph { para_idx, .. }
                        if *para_idx == jump.para_idx
                )
            }) && let Some((_, state)) = app.reader_scroll_list.as_ref()
            {
                let target_ix = block_ix + 1;
                if app.reader_peek_return.is_none() {
                    app.reader_timer.seek_scroll(ch_idx, block_ix);
                }
                state.scroll_to(gpui::ListOffset {
                    item_ix: target_ix,
                    offset_in_item: px(0.0),
                });
            }
        }
        app.reader_scroll_list.as_ref().map(|(_, s)| s.clone())
    } else {
        None
    };

    if app.reader_layout == ReaderLayoutMode::VisualNovel {
        let scene = app
            .vn_slides_cache
            .get(page_idx)
            .and_then(|slide| {
                let path = match &slide.kind {
                    VnSlideKind::Image(path) => Some(path.as_str()),
                    _ if app.vn_background() == "chapter" => slide.scene_image.as_deref(),
                    _ => None,
                };
                path.and_then(|p| open.images.get(p)).map(|a| a.0.clone())
            })
            .or_else(|| app.vn_art.image.clone());
        let gate = app
            .vn_slides_cache
            .get(page_idx)
            .filter(|s| {
                scene.is_some()
                    && app.reader_prefs.vn.style == VnStyle::MoonGate
                    && !app.vn_card_hidden
                    && s.text().is_some()
            })
            .map(|slide| {
                let key = match (app.vn_background(), slide.scene_image.as_deref()) {
                    ("chapter", Some(path)) if open.images.contains_key(path) => {
                        format!("{}:chapter:{path}", open.id)
                    }
                    ("chapter", _) => format!("{}:moon", open.id),
                    (id, _) => format!("{}:{id}", open.id),
                };
                let position = app
                    .reader_prefs
                    .vn
                    .gate_positions
                    .get(&key)
                    .copied()
                    .unwrap_or(0.5);
                (key, position)
            });
        if let Some(retired) = app.vn_art.switch(
            &open.id,
            ch_idx,
            scene,
            gate,
            app.reader_prefs.vn.transitions && !reduce,
        ) {
            let _ = window.drop_image(retired);
        }
    }
    app.reader_search_rects.borrow_mut().clear();
    let stage = render_stage(
        app,
        &open,
        chapter,
        &pages,
        scroll_list_state,
        ch_idx,
        total_chapters,
        page_idx,
        total_pages,
        viewport,
        rth,
        cx,
    );

    let footer = render_reader_footer(
        app,
        ch_idx,
        total_chapters,
        page_idx,
        last_visible_page,
        total_pages,
        ch_pct,
        book_pct,
        ch_through_chars,
        ch_total_chars,
        book_through_chars,
        book_total_chars,
        ch_secs_left,
        book_secs_left,
        rth,
        &app_th,
        cx,
    );

    let mut root = div()
        .relative()
        .flex_1()
        .size_full()
        .flex()
        .flex_col()
        .bg(rth.desk())
        .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
            if this.vn_art.dragging() {
                if ev.pressed_button == Some(MouseButton::Left) {
                    this.vn_art.pan(ev.position);
                    cx.notify();
                } else {
                    this.finish_gate_drag(cx);
                }
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if this.reader_selecting {
                    this.reader_selecting = false;
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                let mut changed = false;
                if this.reader_context_menu.take().is_some() {
                    changed = true;
                }
                if this.close_all_popups() {
                    this.popup_dismissed_at = Instant::now();
                    changed = true;
                }
                let had_overlay = this.reader_aa_open
                    || this.reader_more_open
                    || this.reader_stats_open
                    || this.reader_tts_open
                    || this.reader_contents_open
                    || this.reader_translation.is_some()
                    || (this.reader_search_open && !this.reader_prefs.search_keep_open);
                if had_overlay {
                    this.reader_aa_open = false;
                    this.reader_more_open = false;
                    this.reader_stats_open = false;
                    this.reader_tts_open = false;
                    this.reader_contents_open = false;
                    this.reader_font_dropdown = None;
                    this.reader_translation = None;
                    if !this.reader_prefs.search_keep_open {
                        this.reader_search_open = false;
                    }
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            }),
        )
        // Painted first, so its bubble-phase listener runs after the text's own
        // handlers have recorded whether the pointer is on text.
        .child({
            let ent = cx.entity();
            gpui::canvas(
                |_, _, _| (),
                move |_, _, window: &mut Window, _| {
                    let ent = ent.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase != gpui::DispatchPhase::Bubble {
                            return;
                        }
                        ent.update(cx, |this, cx| this.reader_pointer_moved(ev.position, cx));
                    });
                },
            )
            .absolute()
            .size_0()
        })
        .when_some(top_bar, |d, bar| d.child(bar))
        .when_some(app.tts.last_error(), |d, err| {
            d.child(
                div()
                    .w_full()
                    .px(px(18.0))
                    .py(px(7.0))
                    .bg(with_alpha(app_th.red, 0.16))
                    .border_b_1()
                    .border_color(with_alpha(app_th.red, 0.35))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(app_th.red_ink)
                            .child(icon(Icon::Info, 14.0, false, app_th.red_ink))
                            .child(err),
                    )
                    .child(
                        div()
                            .id("tts-err-dismiss")
                            .cursor(CursorStyle::PointingHand)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.clear_error();
                                cx.notify();
                            }))
                            .child(icon(Icon::X, 13.0, false, app_th.red_ink)),
                    ),
            )
        })
        .child(stage)
        .child(footer);

    // Below every panel, menu and card: the popup belongs to the page text and
    // must not cover the right-click menu or the panels opened over the page.
    if app.active_lookup.is_some() {
        root = root.child(app.dict_popup_view.clone());
    }

    if app.reader_contents_open {
        root = root.child(render_contents_drawer(
            app, &open, ch_idx, rth, &app_th, reduce, window, cx,
        ));
    }

    if app.reader_search_open {
        // After the page, which says where it painted the match.
        let ent = cx.entity();
        let drawer = app_th.sz(SEARCH_DRAWER_W);
        root = root.child(
            gpui::canvas(
                |_, _, _| (),
                move |page, _, _, cx| crate::search_panel::place(&ent, page, drawer, cx),
            )
            .absolute()
            .top(app_th.sz(44.0))
            .bottom(app_th.sz(32.0))
            .left_0()
            .right_0(),
        );
        root = root.child(render_search_drawer(
            app, &open, rth, &app_th, reduce, window, cx,
        ));
    }

    if app.reader_stats_open {
        root = root.child(render_stats_popover(
            app, &open, linux_csd, rth, &app_th, reduce, cx,
        ));
    }

    if app.reader_aa_open {
        root = root.child(render_aa_popover(
            app,
            window,
            window.viewport_size(),
            linux_csd,
            rth,
            &app_th,
            reduce,
            cx,
        ));
    }

    if app.reader_tts_open {
        root = root.child(render_tts_popover(
            app, window, linux_csd, rth, &app_th, reduce, cx,
        ));
    }

    if app.tts.is_active() {
        root = root.child(render_tts_mini_bar(app, rth, &app_th, cx));
    }

    if app.reader_more_open {
        root = root.child(render_more_popover(
            app,
            &open,
            &chapter.label,
            chapter.paragraphs.first().map(String::as_str).unwrap_or(""),
            ch_idx,
            is_bookmarked,
            linux_csd,
            rth,
            &app_th,
            reduce,
            cx,
        ));
    }

    if app.reader_layout == ReaderLayoutMode::VisualNovel && app.vn_backlog_open {
        root = root.child(render_vn_backlog_drawer(
            app, page_idx, rth, &app_th, reduce, cx,
        ));
    }

    if let Some(ctx_menu) = app.reader_context_menu.clone() {
        root = root.child(render_reader_context_menu(
            &ctx_menu,
            &open,
            ch_idx,
            window.viewport_size(),
            rth,
            &app_th,
            cx,
        ));
    }

    if let Some(tr) = app.reader_translation.clone() {
        root = root.child(render_translation_card(
            app,
            &tr,
            &open,
            window.viewport_size(),
            rth,
            &app_th,
            cx,
        ));
    }

    if let Some(ed) = app.reader_note_editor.clone() {
        root = root.child(render_note_editor_modal(app, &ed, rth, &app_th, window, cx));
    }

    if let Some(del) = app.reader_delete_confirm.clone() {
        root = root.child(render_delete_confirm_modal(&del, rth, &app_th, cx));
    }

    root
}

fn reader_popover_right(linux_csd: bool, app_th: &YeduTheme, extra_px: f32) -> Pixels {
    let base = if cfg!(windows) {
        148.0 * app_th.ui_scale
    } else if linux_csd {
        138.0 * app_th.ui_scale
    } else {
        14.0
    };
    // Shift left by the width of the trailing Settings gear button to the right of More.
    px(base + (extra_px + 34.0) * app_th.ui_scale)
}

/// A button in a reader's bar.
pub fn bar_button(
    id: &'static str,
    label: Option<&str>,
    ic: Option<Icon>,
    active: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> Stateful<Div> {
    let fg = if active { rth.accent() } else { rth.subtle() };
    let bg = if active {
        with_alpha(rth.accent(), 0.16)
    } else {
        with_alpha(rth.bar(), 0.0)
    };
    let hover = with_alpha(rth.muted(), 0.16);
    let mut b = div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(app_th.sz(5.0))
        .h(app_th.sz(28.0))
        .px(app_th.sz(8.0))
        .rounded(px(7.0))
        .bg(bg)
        .cursor(CursorStyle::PointingHand)
        .text_size(gpui::rems(12.5 / 16.0))
        .whitespace_nowrap()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(fg)
        .hover(move |s| s.bg(hover))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    if let Some(i) = ic {
        b = b.child(icon(i, 15.0, active, fg));
    }
    if let Some(l) = label {
        b = b.child(l.to_owned());
    }
    b
}

#[allow(clippy::too_many_arguments)]
fn render_reader_bar(
    app: &YeduApp,
    title: &str,
    width: Pixels,
    progress_pct: f32,
    is_bookmarked: bool,
    is_fullscreen: bool,
    is_maximized: bool,
    linux_csd: bool,
    win_controls: WindowControls,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    // Buttons lose their labels where those would run into each other.
    let room = width / app_th.sz(1.0);
    let small = room < 760.0 || (room < 1000.0 && app.reader_peek_return.is_some());
    let tiny = room < 700.0;
    let r_btn = |id: &'static str, label: Option<&str>, ic: Option<Icon>, active: bool| {
        bar_button(id, label, ic, active, rth, app_th)
    };

    let left_inset = if cfg!(target_os = "macos") && !is_fullscreen {
        76.0
    } else {
        14.0
    };

    let right_inset = if cfg!(windows) || linux_csd {
        0.0
    } else {
        14.0
    };
    let show_top_pct = !app.bottom_bar.book_percent && !app.reader_prefs.autohide_bar;
    let more_has_dot = is_bookmarked || {
        #[cfg(feature = "lastingtales")]
        {
            app.store
                .open_book
                .as_ref()
                .is_some_and(|b| app.lt_book_has_active_journey(&b.id))
        }
        #[cfg(not(feature = "lastingtales"))]
        {
            false
        }
    };

    div()
        .w_full()
        .h(app_th.sz(44.0))
        .pl(px(left_inset))
        .pr(px(right_inset))
        .bg(rth.bar())
        .border_b_1()
        .border_color(rth.border())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_shrink()
                .items_center()
                .gap(px(10.0))
                .min_w_0()
                .child(
                    r_btn("reader-back", (!tiny).then_some("Back"), Some(Icon::CaretLeft), false).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.exit_reader(cx);
                        }),
                    ),
                )
                .child(divider_v(16.0, app_th))
                .child(
                    div()
                        .when_some(
                            app.store
                                .open_book
                                .as_ref()
                                .is_some_and(|b| b.lang.is_zh())
                                .then(|| app.chinese_ui_font_family())
                                .flatten(),
                            |d, f| d.font_family(f),
                        )
                        .min_w_0()
                        .text_size(gpui::rems(14.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .truncate()
                        .child(title.to_owned()),
                )
                .when(show_top_pct && !tiny, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(rth.muted())
                            .child(format!("{progress_pct:.0}%")),
                    )
                })
                .when_some(app.store.open_book.as_ref().and_then(|b| then(app, &b.id)), |d, t| {
                    d.child(
                        div()
                            .id("reader-then")
                            .flex_shrink_0()
                            .px(app_th.sz(9.0))
                            .py(app_th.sz(3.0))
                            .rounded_full()
                            .bg(with_alpha(rth.accent(), 0.18))
                            .border_1()
                            .border_color(with_alpha(rth.accent(), 0.40))
                            .cursor(CursorStyle::PointingHand)
                            .text_size(gpui::rems(11.5 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .text_color(rth.accent())
                            .tooltip(tip(
                                "Highlights the words you didn’t know then. Your vocabulary is unchanged.",
                                app_th.dark,
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_then = None;
                                crate::reader_state::invalidate_word_mark_cache();
                                cx.notify();
                            }))
                            .child(format!("Unknown on {} · Show current", t.day)),
                    )
                })
                .when_some(app.reader_peek_return, |d, _ret| {
                    let depth = app.reader_back_stack.len().max(1);
                    let back_lbl = if depth > 1 {
                        format!("Back to place ({depth})")
                    } else {
                        "Back to place".to_owned()
                    };
                    // The open search panel has these buttons too.
                    let has_search_hits =
                        !app.reader_search_hits.is_empty() && !(small && app.reader_search_open);
                    d.child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("reader-peek-return")
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(5.0))
                                    .px(app_th.sz(9.0))
                                    .py(app_th.sz(3.0))
                                    .rounded_full()
                                    .bg(with_alpha(rth.accent(), 0.18))
                                    .border_1()
                                    .border_color(with_alpha(rth.accent(), 0.40))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_nowrap()
                                    .text_color(rth.accent())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.return_from_reader_peek(cx);
                                    }))
                                    .child(icon(Icon::ArrowUUpLeft, 12.0, false, rth.accent()))
                                    .tooltip(tip("Back to where you were reading", app_th.dark))
                                    .when(!tiny, |d| d.child(back_lbl)),
                            )
                            .child(
                                div()
                                    .id("reader-peek-read-here")
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .px(app_th.sz(8.0))
                                    .py(app_th.sz(3.0))
                                    .rounded_full()
                                    .bg(with_alpha(rth.muted(), 0.12))
                                    .border_1()
                                    .border_color(rth.border())
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .whitespace_nowrap()
                                    .text_color(rth.subtle())
                                    .tooltip(tip(
                                        "Stay at this location and clear the back stack",
                                        app_th.dark,
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.accept_reader_peek_here(cx);
                                    }))
                                    .map(|d| {
                                        if tiny {
                                            d.child(icon(Icon::Check, 12.0, false, rth.subtle()))
                                        } else {
                                            d.child("Read here")
                                        }
                                    }),
                            )
                            .when(has_search_hits, |row| {
                                row.child(
                                    div()
                                        .id("reader-peek-prev-hit")
                                        .px(px(5.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(|s| s.bg(with_alpha(rth.muted(), 0.16)))
                                        .tooltip(tip("Previous search match", app_th.dark))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.step_reader_search_hit(-1, cx);
                                        }))
                                        .child(icon(Icon::CaretUp, 12.0, false, rth.subtle())),
                                )
                                .child(
                                    div()
                                        .id("reader-peek-next-hit")
                                        .px(px(5.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(|s| s.bg(with_alpha(rth.muted(), 0.16)))
                                        .tooltip(tip("Next search match", app_th.dark))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.step_reader_search_hit(1, cx);
                                        }))
                                        .child(icon(Icon::CaretDown, 12.0, false, rth.subtle())),
                                )
                            }),
                    )
                }),
        )
        .child(title_drag(is_maximized))
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(3.0))
                .child(
                    r_btn(
                        "reader-contents-btn",
                        (!small).then_some("Contents"),
                        Some(Icon::List),
                        app.reader_contents_open,
                    )
                    .tooltip(tip(
                        "Table of Contents, Bookmarks & Saved Passages (C)",
                        app_th.dark,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_reader_contents(cx);
                    })),
                )
                .child(
                    r_btn(
                        "reader-search-btn",
                        None,
                        Some(Icon::MagnifyingGlass),
                        app.reader_search_open,
                    )
                    .tooltip(tip("Search text inside this book (Ctrl+F)", app_th.dark))
                    .on_click(cx.listener(|this, _, win, cx| {
                        this.toggle_reader_search(win, cx);
                    })),
                )
                .child(
                    r_btn(
                        "reader-tts-btn",
                        (!small).then(|| {
                            if app.tts.is_playing() {
                                "Reading…"
                            } else if app.tts.is_paused() {
                                "Paused"
                            } else {
                                "Read aloud"
                            }
                        }),
                        Some(if app.tts.is_playing() {
                            Icon::Pause
                        } else {
                            Icon::Play
                        }),
                        app.tts.is_active() || app.reader_tts_open,
                    )
                    .tooltip(tip(
                        "Read aloud controls, voice switcher, speed & pre-generation (K)",
                        app_th.dark,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let next = !this.reader_tts_open;
                        this.close_reader_overlays();
                        this.reader_tts_open = next;
                        cx.notify();
                    })),
                )
                .child({
                    let tracking = !app.reader_timer.paused && !app.reader_timer.idle_paused;
                    r_btn(
                        "reader-track-toggle-btn",
                        None,
                        Some(if tracking { Icon::Pause } else { Icon::Play }),
                        false,
                    )
                    .tooltip(tip(
                        if tracking {
                            "Stop reading tracking (P)"
                        } else if app.reader_timer.idle_paused {
                            "Resume reading tracking (P)"
                        } else {
                            "Start reading tracking (P)"
                        },
                        app_th.dark,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_reader_tracking(cx);
                    }))
                })
                .child(
                    r_btn(
                        "reader-stats-btn",
                        (!small).then_some("Stats"),
                        Some(Icon::Hourglass),
                        app.reader_stats_open,
                    )
                    .tooltip(tip(
                        "Live session time, reading speed & daily goal progress",
                        app_th.dark,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let next = !this.reader_stats_open;
                        this.close_reader_overlays();
                        this.reader_stats_open = next;
                        cx.notify();
                    })),
                )
                .child(
                    r_btn("reader-aa-btn", Some("Aa"), None, app.reader_aa_open)
                        .tooltip(tip(
                            "Reader layout, typography, themes & bottom bar",
                            app_th.dark,
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = !this.reader_aa_open;
                            this.close_reader_overlays();
                            this.reader_aa_open = next;
                            if next {
                                this.sync_numeric_inputs(cx);
                            }
                            cx.notify();
                        })),
                )
                .child(
                    r_btn(
                        "reader-more-btn",
                        None,
                        Some(Icon::DotsThree),
                        app.reader_more_open,
                    )
                    .relative()
                    .tooltip(tip("Bookmark, Focus mode & more", app_th.dark))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let next = !this.reader_more_open;
                        this.close_reader_overlays();
                        this.reader_more_open = next;
                        cx.notify();
                    }))
                    .when(more_has_dot, |btn| {
                        btn.child(
                            div()
                                .absolute()
                                .top(px(4.0))
                                .right(px(4.0))
                                .w(px(5.0))
                                .h(px(5.0))
                                .rounded_full()
                                .bg(rth.accent()),
                        )
                    }),
                )
                .child({
                    let settings_dot = if app.installed_update.is_some() {
                        Some(app_th.green)
                    } else if app.pending_update.is_some() {
                        Some(app_th.blue)
                    } else {
                        None
                    };
                    r_btn(
                        "reader-settings-btn",
                        None,
                        Some(Icon::Gear),
                        app.active_modal == Some(ActiveModal::Settings),
                    )
                    .relative()
                    .tooltip(tip(
                        if let Some((_, tag)) = &app.installed_update {
                            format!(
                                "Settings — Update {} ready to restart (Ctrl+,)",
                                format_update_tag(tag)
                            )
                        } else if let Some(rel) = &app.pending_update {
                            format!(
                                "Settings — Update available ({}) (Ctrl+,)",
                                format_update_tag(&rel.tag)
                            )
                        } else {
                            "Settings — Appearance, Reader, Dictionary, Anki & Read aloud (Ctrl+,)"
                                .to_owned()
                        },
                        app_th.dark,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.active_modal == Some(ActiveModal::Settings) {
                            this.modal_return = None;
                            this.close_active_modal(None, cx);
                        } else {
                            this.close_reader_overlays();
                            this.modal_return = None;
                            let target = if this.installed_update.is_some()
                                || this.pending_update.is_some()
                            {
                                this.settings_about_tab = AboutTab::Updates;
                                SettingsPage::About
                            } else {
                                this.settings_page
                            };
                            this.open_settings(target, cx);
                        }
                    }))
                    .when_some(settings_dot, |btn, dot| {
                        btn.child(
                            div()
                                .absolute()
                                .top(app_th.sz(4.0))
                                .right(app_th.sz(4.0))
                                .w(app_th.sz(6.0))
                                .h(app_th.sz(6.0))
                                .rounded_full()
                                .bg(dot)
                                .border_1()
                                .border_color(rth.bar()),
                        )
                    })
                })
                .map(|d| {
                    window_buttons(d, is_maximized, linux_csd, win_controls, rth, app_th, cx)
                }),
        )
}

/// The window's own buttons at the end of a bar that stands for its title bar.
pub fn window_buttons(
    bar: Div,
    is_maximized: bool,
    linux_csd: bool,
    win_controls: WindowControls,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let cap_hover = with_alpha(rth.muted(), 0.16);
    let cap_fg = rth.subtle();
    bar.when(cfg!(windows), |d| {
        d.child(divider_v(16.0, app_th))
            .child(
                div()
                    .id("reader-win-min")
                    .w(app_th.sz(44.0))
                    .h(app_th.sz(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(cap_hover))
                    .window_control_area(WindowControlArea::Min)
                    .child(icon(Icon::Minus, 14.0, false, cap_fg)),
            )
            .child(
                div()
                    .id("reader-win-max")
                    .w(app_th.sz(44.0))
                    .h(app_th.sz(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(cap_hover))
                    .window_control_area(WindowControlArea::Max)
                    .child(icon(
                        if is_maximized {
                            Icon::Copy
                        } else {
                            Icon::Square
                        },
                        13.0,
                        false,
                        cap_fg,
                    )),
            )
            .child(
                div()
                    .id("reader-win-close")
                    .w(app_th.sz(46.0))
                    .h(app_th.sz(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(hex(0xc42b1c)))
                    .window_control_area(WindowControlArea::Close)
                    .child(icon(Icon::X, 14.0, false, cap_fg)),
            )
    })
    .when(linux_csd, |d| {
        d.child(divider_v(16.0, app_th))
            .when(win_controls.minimize, |d| {
                d.child(
                    div()
                        .id("reader-win-min")
                        .w(app_th.sz(40.0))
                        .h(app_th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(cap_hover))
                        .tooltip(tip("Minimize", app_th.dark))
                        .on_click(|_, window, _| window.minimize_window())
                        .child(icon(Icon::Minus, 14.0, false, cap_fg)),
                )
            })
            .when(win_controls.maximize, |d| {
                d.child(
                    div()
                        .id("reader-win-max")
                        .w(app_th.sz(40.0))
                        .h(app_th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(cap_hover))
                        .tooltip(tip(
                            if is_maximized { "Restore" } else { "Maximize" },
                            app_th.dark,
                        ))
                        .on_click(|_, window, _| window.zoom_window())
                        .child(icon(
                            if is_maximized {
                                Icon::Copy
                            } else {
                                Icon::Square
                            },
                            13.0,
                            false,
                            cap_fg,
                        )),
                )
            })
            .child(
                div()
                    .id("reader-win-close")
                    .w(app_th.sz(44.0))
                    .h(app_th.sz(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(hex(0xc42b1c)))
                    .tooltip(tip("Close", app_th.dark))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_window(window, cx);
                    }))
                    .child(icon(Icon::X, 14.0, false, cap_fg)),
            )
    })
}

/// The empty part of such a bar, which moves the window.
pub fn title_drag(is_maximized: bool) -> Div {
    if cfg!(windows) {
        div()
            .flex_1()
            .min_w(px(20.0))
            .h_full()
            .pt(if is_maximized { px(0.0) } else { px(5.0) })
            .child(
                div()
                    .id("reader-titlebar-drag")
                    .size_full()
                    .window_control_area(WindowControlArea::Drag),
            )
    } else {
        div().flex_1().min_w(px(20.0)).h_full().child(
            div()
                .id("reader-titlebar-drag")
                .size_full()
                .on_mouse_down(MouseButton::Left, |ev, window, _| {
                    if ev.click_count == 2 {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                })
                .on_mouse_down(MouseButton::Right, |ev, window, _| {
                    window.show_window_menu(ev.position);
                }),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn render_reader_footer(
    app: &YeduApp,
    ch_idx: usize,
    total_chapters: usize,
    page_idx: usize,
    last_visible_page: usize,
    total_pages: usize,
    ch_pct: f64,
    book_pct: f64,
    ch_through_chars: u64,
    ch_total_chars: u64,
    book_through_chars: u64,
    book_total_chars: u64,
    ch_secs_left: f64,
    book_secs_left: f64,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let bb = app.bottom_bar;

    let goal_listening = app.store.summary.goal_listening;
    let speed_audio = app.store.summary.speed_audio;
    let eff_sess_secs = if goal_listening {
        app.reader_timer.active_secs + app.reader_timer.listen_secs
    } else {
        app.reader_timer.active_secs
    };
    let eff_sess_chars = if goal_listening {
        app.reader_timer.chars_read + app.reader_timer.listen_chars
    } else {
        app.reader_timer.chars_read
    };
    let mut left_parts: Vec<String> = Vec::new();
    if bb.session_time {
        let dur = fmt_duration(eff_sess_secs);
        if app.reader_tts_playing {
            left_parts.push(format!("Listening · {dur}"));
        } else if app.reader_timer.paused {
            left_parts.push(format!("Paused (P) · {dur}"));
        } else if app.reader_timer.idle_paused {
            left_parts.push(format!("Idle · {dur}"));
        } else {
            left_parts.push(dur);
        }
    }
    let book_lang = app
        .store
        .open_book
        .as_ref()
        .map(|b| b.lang)
        .unwrap_or(Lang::Zh);
    let unit_labels = reader_unit_labels(book_lang);
    if bb.session_chars {
        left_parts.push(format!("{} {}", fmt_int(eff_sess_chars), unit_labels.short));
    }
    if bb.session_speed {
        if let Some(spd) = app.reader_timer.cpm_for(speed_audio) {
            left_parts.push(format!(
                "{} {}",
                fmt_int(spd.round() as u64),
                unit_labels.speed
            ));
        } else {
            left_parts.push(format!("— {}", unit_labels.speed));
        }
    }
    let left_text = left_parts.join(" · ");

    let center_text = if bb.page_number {
        let page_str = if last_visible_page > page_idx {
            format!(
                "{}–{} / {}",
                page_idx + 1,
                last_visible_page + 1,
                total_pages
            )
        } else {
            format!("{} / {}", page_idx + 1, total_pages)
        };
        format!(
            "Page {page_str}  ·  Ch. {} / {}",
            ch_idx + 1,
            total_chapters
        )
    } else {
        String::new()
    };

    let mut right_parts: Vec<String> = Vec::new();
    let mut ch_bits = Vec::new();
    if bb.chapter_percent {
        ch_bits.push(format!("{ch_pct:.0}%"));
    }
    if bb.chapter_chars {
        ch_bits.push(format!(
            "{} / {}",
            fmt_int(ch_through_chars),
            fmt_int(ch_total_chars)
        ));
    }
    if bb.chapter_time_left {
        if ch_secs_left < 60.0 {
            ch_bits.push("<1 min left".to_owned());
        } else {
            ch_bits.push(format!("{} left", fmt_duration(ch_secs_left)));
        }
    }
    if !ch_bits.is_empty() {
        right_parts.push(format!("Chapter {}", ch_bits.join(" · ")));
    }

    let mut book_bits = Vec::new();
    if bb.book_percent {
        book_bits.push(format!("{book_pct:.0}%"));
    }
    if bb.book_chars {
        book_bits.push(format!(
            "{} / {}",
            fmt_int(book_through_chars),
            fmt_int(book_total_chars)
        ));
    }
    if bb.book_time_left {
        if book_secs_left < 60.0 {
            book_bits.push("<1 min left".to_owned());
        } else {
            book_bits.push(format!("{} left", fmt_duration(book_secs_left)));
        }
    }
    if !book_bits.is_empty() {
        right_parts.push(format!("Book {}", book_bits.join(" · ")));
    }
    let right_text = right_parts.join("  ·  ");

    let today = app
        .store
        .summary
        .days
        .get(&app.store.summary.today)
        .copied()
        .unwrap_or_default();
    let goal = app.store.summary.goal;
    let target_mins = goal.map(|g| g.minutes).unwrap_or(0);
    let target_chars = goal.map(|g| g.chars).unwrap_or(0);
    let goal_listening = app.store.summary.goal_listening;
    let base_today_secs = if goal_listening {
        today.read_secs + today.listen_secs
    } else {
        today.read_secs
    };
    let live_unflushed_secs = app.reader_timer.unflushed_read_secs()
        + if goal_listening {
            (app.reader_timer.listen_secs - app.reader_timer.flushed_totals.listen_secs).max(0.0)
        } else {
            0.0
        };
    let total_today_secs = base_today_secs + live_unflushed_secs;
    let base_today_chars = if goal_listening {
        today.read_chars.saturating_add(today.listen_chars)
    } else {
        today.read_chars
    };
    let live_unflushed_chars = app
        .reader_timer
        .chars_read
        .saturating_sub(app.reader_timer.flushed_totals.read_chars)
        .saturating_add(if goal_listening {
            app.reader_timer
                .listen_chars
                .saturating_sub(app.reader_timer.flushed_totals.listen_chars)
        } else {
            0
        });
    let total_today_chars = base_today_chars.saturating_add(live_unflushed_chars);
    let mins_frac = if target_mins > 0 {
        (total_today_secs as f32 / (target_mins as f32 * 60.0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let chars_frac = if target_chars > 0 {
        (total_today_chars as f32 / target_chars as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let goal_frac = if target_mins > 0 && target_chars > 0 {
        mins_frac.min(chars_frac)
    } else if target_mins > 0 {
        mins_frac
    } else if target_chars > 0 {
        chars_frac
    } else {
        0.0
    };
    let has_goal = target_mins > 0 || target_chars > 0;
    let goal_fill = if has_goal && goal_frac >= 1.0 {
        app_th.green
    } else {
        rth.accent()
    };

    let has_text = bb.has_any_text();
    if !has_text && !bb.goal_bar {
        return div().id("reader-footer-empty");
    }

    let mut bar = div()
        .id("reader-footer-bar")
        .w_full()
        .when(has_text, |d| d.h(app_th.sz(32.0)))
        .bg(rth.desk())
        .flex()
        .flex_col()
        .when(has_text, |d| {
            d.cursor(CursorStyle::PointingHand)
                .tooltip(tip(
                    "Click to open live reading session & daily goal stats",
                    app_th.dark,
                ))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    let next = !this.reader_stats_open;
                    this.close_reader_overlays();
                    this.reader_stats_open = next;
                    cx.notify();
                }))
        })
        .when(bb.goal_bar, |d| {
            let celebrating = app
                .goal_celebrate_until
                .is_some_and(|u| std::time::Instant::now() < u);
            if celebrating {
                // 5-second Catppuccin rainbow shimmer celebration bar
                let palette = [
                    app_th.red,
                    app_th.peach,
                    app_th.yellow,
                    app_th.green,
                    app_th.teal,
                    app_th.blue,
                    app_th.mauve,
                    app_th.pink,
                ];
                let shift = app.mascot_view.read(cx).state.frame % palette.len();
                let mut bar = div().w_full().h(px(3.5)).flex();
                for i in 0..palette.len() {
                    let c = palette[(i + shift) % palette.len()];
                    bar = bar.child(div().flex_1().h_full().bg(c));
                }
                d.child(bar)
            } else {
                d.child(
                    div()
                        .w_full()
                        .h(px(2.0))
                        .bg(with_alpha(rth.border(), 0.45))
                        .child(div().h_full().w(gpui::relative(goal_frac)).bg(goal_fill)),
                )
            }
        });

    if has_text {
        bar = bar.child(
            div()
                .flex_1()
                .w_full()
                .px(px(22.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .text_size(gpui::rems(11.5 / 16.0))
                .text_color(rth.muted())
                .child(div().flex_1().min_w_0().truncate().child(left_text))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rth.subtle())
                        .child(center_text),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .justify_end()
                        .child(div().truncate().child(right_text)),
                ),
        );
    }
    bar
}

#[allow(clippy::too_many_arguments)]
fn render_stage(
    app: &YeduApp,
    open: &crate::store::OpenBook,
    chapter: &crate::store::ChapterView,
    pages: &[PageSlice],
    scroll_list_state: Option<gpui::ListState>,
    ch_idx: usize,
    total_chapters: usize,
    page_idx: usize,
    total_pages: usize,
    viewport: gpui::Size<Pixels>,
    rth: &ReaderTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let font_size = app.effective_reader_font_size();
    let line_h = font_size * app.effective_reader_line_height();
    let para_gap = resolved_paragraph_gap(font_size, app.reader_prefs.paragraph_spacing);
    let open_trad = open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
    let reader_font = SharedString::from(active_reader_font_for_script(
        &app.reader_prefs,
        &app.reader_fonts,
        open.lang,
        open_trad,
    ));
    let slot_fonts: [SharedString; 3] = [
        SharedString::from(resolve_slot_gpui_font_for_script(
            &app.reader_prefs,
            &app.reader_fonts,
            ReaderFontSlot::Serif,
            open.lang,
            open_trad,
        )),
        SharedString::from(resolve_slot_gpui_font_for_script(
            &app.reader_prefs,
            &app.reader_fonts,
            ReaderFontSlot::Sans,
            open.lang,
            open_trad,
        )),
        SharedString::from(resolve_slot_gpui_font_for_script(
            &app.reader_prefs,
            &app.reader_fonts,
            ReaderFontSlot::Kai,
            open.lang,
            open_trad,
        )),
    ];
    let show_ruby = app.reader_prefs.show_ruby;
    let reader_weight = FontWeight(active_reader_weight_for_script(
        &app.reader_prefs,
        &app.reader_fonts,
        open.lang,
        open_trad,
    ) as f32);
    let subtitles = app.reader_layout == ReaderLayoutMode::VisualNovel
        && app.reader_prefs.vn.style == VnStyle::Afterglow;
    let typo_opts = TypographyOpts {
        korean: open.lang.is_ko(),
        squeeze_punct: app.reader_prefs.squeeze_punct,
        latin_gap: app.reader_prefs.latin_gap,
        justify: !subtitles,
        centered: subtitles,
        ko_breaks: app.reader_prefs.ko_breaks,
        end_aligned: false,
        japanese: open.lang.is_ja(),
        traditional: open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant,
        latin: open
            .lang
            .is_latin()
            .then_some(hanstat_reading_core::typeset::LatinOpts {
                lang: open.lang,
                hyphenate: app.reader_prefs.latin_hyphenation,
                optical_margins: app.reader_prefs.latin_optical_margins,
                fr_canadian: false,
                hyphen_w: 0.0,
            }),
    };
    let entity = cx.entity().clone();
    let modifier = app.dict_engine.modifier;
    let hover_targets = app.reader_hover_targets.clone();
    let active_lookup = app.active_lookup.clone();
    let active_selection = app.reader_selection.clone();
    let highlight_mode = app.reader_word_highlights;
    let knowledge = app.knowledge_of(open.lang).cloned();
    let (marked, highlight_mode) = match then(app, &open.id) {
        Some(t) => (Some(t.knowledge.clone()), WordHighlightMode::UnknownOnly),
        None => (knowledge.clone(), highlight_mode),
    };
    let user_names = &app.reader_names(open.lang);
    let match_forms = app.store.known.match_word_forms;
    let search_norm_q: Arc<Vec<char>> = if app.reader_search_open {
        Arc::clone(&app.reader_search_norm_query)
    } else {
        Arc::new(Vec::new())
    };
    let search_raw_q: SharedString = if app.reader_search_open {
        SharedString::from(app.reader_search_input.read(cx).value.clone())
    } else {
        SharedString::default()
    };
    let furigana_mode = app.reader_furigana;
    let active_search_hit: Option<(usize, Range<usize>)> = if app.reader_search_open {
        app.reader_search_active_hit
            .and_then(|i| app.reader_search_hits.get(i))
            .filter(|h| h.chapter == ch_idx)
            .map(|h| (h.para_idx, h.byte_range.clone()))
    } else {
        None
    };

    let ko_indent = app.reader_prefs.ko_indent;
    let make_para = |idx: usize, text: &str, byte_offset: usize, indent: bool| {
        let rendered = SharedString::from(text.to_owned());
        let ja = open.lang.is_ja();
        let lay = chapter.layout_of(idx);
        let first_line_indent = if ja {
            if indent {
                chapter.ja_indent_em(idx) * font_size
            } else {
                0.0
            }
        } else if open.lang.is_ko() {
            if indent {
                chapter.ko_indent_em(idx, ko_indent) * font_size
            } else {
                0.0
            }
        } else if indent && open.lang.is_latin() {
            chapter.latin_indent_em(idx) * font_size
        } else if indent && open.lang.is_zh() {
            chapter.zh_indent_em(idx) * font_size
        } else {
            0.0
        };
        let highlights = active_lookup
            .as_ref()
            .filter(|a| a.chapter_idx == ch_idx && a.para_idx == idx)
            .map(|a| a.highlight_byte_ranges.clone())
            .unwrap_or_default();
        let search_ranges = if search_norm_q.is_empty() {
            Vec::new()
        } else {
            find_search_byte_ranges_for_lang(&rendered, &search_raw_q, &search_norm_q, open.lang)
        };
        let search_active_range = active_search_hit
            .as_ref()
            .filter(|(p, _)| *p == idx)
            .and_then(|(_, r)| {
                let slice_end = byte_offset + rendered.len();
                if r.end <= byte_offset || r.start >= slice_end {
                    return None;
                }
                let rel_s = r.start.saturating_sub(byte_offset);
                let rel_e = r.end.min(slice_end).saturating_sub(byte_offset);
                (rel_s < rel_e
                    && rendered.is_char_boundary(rel_s)
                    && rendered.is_char_boundary(rel_e))
                .then_some(rel_s..rel_e)
            });
        let selection_range = active_selection
            .as_ref()
            .filter(|s| s.chapter_idx == ch_idx && s.para_idx == idx)
            .map(ReaderSelection::byte_range)
            .filter(|r| r.start < r.end);
        let word_marks = if let Some(k) = &marked {
            compute_word_marks(
                chapter.original_text(idx, byte_offset, &rendered),
                k,
                user_names,
                highlight_mode,
                open.lang,
                match_forms,
            )
        } else {
            Arc::new(Vec::new())
        };
        let highlight_audio = app.reader_layout != ReaderLayoutMode::VisualNovel;
        let tts_sent_range = app.tts.current_sentence().and_then(|(p, r)| {
            if !highlight_audio || p != idx {
                return None;
            }
            let slice_end = byte_offset + rendered.len();
            if r.end <= byte_offset || r.start >= slice_end {
                return None;
            }
            let rel_s = r.start.saturating_sub(byte_offset);
            let rel_e = r.end.min(slice_end).saturating_sub(byte_offset);
            (rel_s < rel_e && rendered.is_char_boundary(rel_s) && rendered.is_char_boundary(rel_e))
                .then_some(rel_s..rel_e)
        });
        let tts_bg =
            if highlight_audio && tts_sent_range.is_none() && app.tts.current_para() == Some(idx) {
                Some(with_alpha(hex(rth.cyan), 0.20))
            } else {
                None
            };

        let rendered_len = rendered.len();
        let mut para_ink = lay
            .block_color
            .map(|c| book_text_hsla(c, rth.page, rth.dark))
            .unwrap_or_else(|| rth.ink());
        if let Some(op) = lay.block_opacity {
            para_ink.a *= op;
        }
        let css_spans = css_spans_in_slice(
            chapter.css_spans_of(idx),
            chapter.links_of(idx),
            byte_offset,
            rendered_len,
            rth.page,
            rth.dark,
            rth.accent(),
            &slot_fonts,
        );
        let links_in_slice: Vec<ParaLink> = chapter
            .links_of(idx)
            .iter()
            .filter_map(|lk| {
                let s = lk.bytes.start.max(byte_offset);
                let e = lk.bytes.end.min(byte_offset + rendered_len);
                (s < e).then(|| ParaLink {
                    bytes: s - byte_offset..e - byte_offset,
                    spine: lk.spine,
                    fragment: lk.fragment.clone(),
                })
            })
            .collect();
        let saved_ranges: Vec<(String, Range<usize>)> = app
            .bookmarks
            .saved_passage_byte_ranges_for_para(&open.id, ch_idx, chapter, idx)
            .into_iter()
            .filter_map(|(id, r)| {
                let s = r.start.max(byte_offset);
                let e = r.end.min(byte_offset + rendered_len);
                (s < e).then(|| (id, s - byte_offset..e - byte_offset))
            })
            .collect();
        let para_line_h = if lay.line_height > 0.0 {
            (font_size * lay.line_height.clamp(1.0, 3.0)).max(16.0)
        } else {
            line_h
        };
        let block_bg = lay.block_bg.map(|c| {
            let mut h = book_fill_hsla(c, rth.dark);
            if let Some(op) = lay.block_opacity {
                h.a *= op;
            }
            h
        });
        let block_border = (lay.block_border_width_em > 0.0).then(|| {
            let bc = lay
                .block_border_color
                .map(|c| book_fill_hsla(c, rth.dark))
                .unwrap_or_else(|| rth.border());
            (bc, (lay.block_border_width_em * font_size).clamp(1.0, 4.0))
        });
        let block_radius = (lay.block_radius_em * font_size).clamp(0.0, 14.0);
        ReaderParagraph {
            entity: entity.clone(),
            book_id: open.id.clone(),
            chapter_idx: ch_idx,
            para_idx: idx,
            byte_offset,
            text: rendered,
            font_family: reader_font.clone(),
            font_weight: reader_weight,
            font_size: px(font_size),
            line_height: px(para_line_h),
            first_line_indent,
            typo_opts: para_typo_opts(typo_opts, Some(lay.align), lay.word_break, lay.hyphens),
            margin_start: lay.start_em * font_size,
            margin_end: lay.end_em * font_size,
            pad_top: lay.pad_top * font_size,
            pad_bottom: lay.pad_bottom * font_size,
            quote: lay.quote,
            list_item: lay.list_item,
            side_borders: [
                lay.border_top > 0.0,
                lay.border_right > 0.0,
                lay.border_bottom > 0.0,
                lay.border_left > 0.0,
            ],
            links: links_in_slice,
            saved_ranges,
            saved_bg: with_alpha(hex(rth.yellow), if rth.dark { 0.22 } else { 0.28 }),
            accent_color: rth.accent(),
            border_color: rth.border(),
            ink: para_ink,
            page_rgb: rth.page,
            dark_theme: rth.dark,
            css_spans,
            block_bg,
            block_border,
            block_radius,
            secondary_ink: rth.muted(),
            highlight_bg: with_alpha(hex(rth.yellow), if rth.dark { 0.30 } else { 0.38 }),
            search_bg: with_alpha(hex(rth.yellow), if rth.dark { 0.26 } else { 0.36 }),
            search_active_bg: with_alpha(hex(rth.orange), if rth.dark { 0.44 } else { 0.46 }),
            search_active_border: hex(rth.orange),
            search_ranges,
            search_active_range,
            search_rects: Rc::clone(&app.reader_search_rects),
            selection_bg: with_alpha(rth.accent(), if rth.dark { 0.34 } else { 0.26 }),
            selection_range,
            tts_sent_bg: with_alpha(hex(rth.cyan), if rth.dark { 0.28 } else { 0.24 }),
            tts_sent_range,
            word_colors: [
                hex(rth.words[0]),
                hex(rth.words[1]),
                hex(rth.words[2]),
                hex(rth.words[3]),
                hex(rth.words[4]),
            ],
            highlight_underline: app.reader_prefs.highlight_underline,
            highlight_by_anki: highlight_mode == WordHighlightMode::ByAnkiStatus,
            highlight_statuses: app.reader_prefs.highlight_statuses,
            tts_bg,
            highlights,
            word_marks,
            ruby: if show_ruby {
                let para_src = chapter
                    .paragraphs
                    .get(idx)
                    .map(String::as_str)
                    .unwrap_or(text);
                let full_ruby = compute_para_ruby(
                    para_src,
                    chapter.ruby_of(idx),
                    knowledge.as_deref(),
                    furigana_mode,
                    open.lang,
                );
                ruby_in_slice(&full_ruby, byte_offset, rendered_len)
            } else {
                Vec::new()
            },
            emphasis: emphasis_in_slice(chapter.emphasis_of(idx), byte_offset, rendered_len),
            emphasis_under: open.lang.is_zh(),
            modifier,
            hover_targets: hover_targets.clone(),
            reveal_bytes: None,
        }
    };

    let nav_arrow = |id: &'static str, ic: Icon, enabled: bool, delta: isize| {
        div()
            .id(id)
            .flex_none()
            .w(px(36.0))
            .h(px(72.0))
            .rounded(px(10.0))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .when(enabled, |d| {
                d.cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(with_alpha(rth.muted(), 0.14)))
                    .tooltip(tip(
                        if delta < 0 {
                            "Previous page"
                        } else {
                            "Next page"
                        },
                        rth.dark,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if this.reader_layout == ReaderLayoutMode::VisualNovel {
                            if delta > 0 {
                                this.vn_advance(cx);
                            } else {
                                this.vn_card_hidden = false;
                                this.step_reader_page(-1, cx);
                            }
                        } else {
                            this.step_reader_page(delta, cx);
                        }
                    }))
            })
            .when(!enabled, |d| d.opacity(0.20))
            .child(icon(ic, 20.0, false, rth.subtle()))
    };

    let sheet_shadow = vec![gpui::BoxShadow {
        color: gpui::hsla(0.0, 0.0, 0.0, if rth.dark { 0.45 } else { 0.14 }),
        offset: gpui::point(px(0.0), px(8.0)),
        blur_radius: px(28.0),
        spread_radius: px(0.0),
    }];

    let is_vertical = app.reader_layout == ReaderLayoutMode::Vertical;

    let render_page_item = |bi: usize, item: &PageItem, max_img_w: f32| -> AnyElement {
        match item {
            PageItem::ChapterTitle(title) => div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(rth.border())
                .font_family(reader_font.clone())
                .text_size(px(font_size + 4.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rth.text())
                .child(title.clone())
                .into_any_element(),
            PageItem::Heading(text, start) => div()
                .pl(px(*start))
                .pt(px(6.0))
                .pb(px(2.0))
                .font_family(reader_font.clone())
                .text_size(px(font_size + 3.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rth.text())
                .child(text.clone())
                .into_any_element(),
            PageItem::Rule => div()
                .w_full()
                .py(px(6.0))
                .flex()
                .justify_center()
                .child(div().w(px(140.0)).h(px(1.0)).bg(rth.border()))
                .into_any_element(),
            PageItem::Image { path, fit_page } => {
                if let Some((render_img, iw, ih)) = open.images.get(path) {
                    let cap_w = if *fit_page {
                        max_img_w
                    } else {
                        max_img_w * 0.85
                    };
                    let cap_h = (f32::from(viewport.height) - 210.0).clamp(240.0, 620.0);
                    let scale = (cap_w / (*iw).max(1.0))
                        .min(cap_h / (*ih).max(1.0))
                        .min(1.0);
                    let dw = (*iw * scale).max(60.0);
                    let dh = (*ih * scale).max(40.0);
                    div()
                        .w_full()
                        .py(px(6.0))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .rounded(px(8.0))
                                .overflow_hidden()
                                .border_1()
                                .border_color(rth.border())
                                .child(img(render_img.clone()).w(px(dw)).h(px(dh))),
                        )
                        .into_any_element()
                } else {
                    div().into_any_element()
                }
            }
            PageItem::Paragraph {
                text,
                para_idx,
                byte_offset,
                indent,
                uncounted,
                spoiler,
            } => {
                let p_idx = *para_idx;
                if *spoiler {
                    let revealed = app.reader_revealed_spoilers.contains(&(ch_idx, p_idx));
                    let trans_size = (font_size * 0.80).clamp(13.5, 19.5);
                    return render_spoiler_translation(
                        ("spoiler-blk", bi),
                        text,
                        revealed,
                        trans_size,
                        open.lang,
                        false,
                        ch_idx,
                        p_idx,
                        rth,
                        cx.entity().clone(),
                    )
                    .into_any_element();
                }
                let el = make_para(p_idx, text, *byte_offset, *indent);
                if *uncounted {
                    div()
                        .w_full()
                        .opacity(0.68)
                        .pl(px(10.0))
                        .border_l_2()
                        .border_color(rth.border())
                        .child(el)
                        .into_any_element()
                } else {
                    el.into_any_element()
                }
            }
        }
    };

    let mscale = app.reader_prefs.margins.clamp(0.5, 1.8);
    let pad_single = (48.0 * mscale).round();
    let pad_spread = (38.0 * mscale).round();
    let is_book_end = ch_idx + 1 >= total_chapters
        && (app.reader_layout == ReaderLayoutMode::ContinuousScroll
            || page_idx + 1 >= total_pages
            || (app.reader_layout == ReaderLayoutMode::TwoPageSpread
                && page_idx + 2 >= total_pages));
    let book_already_read = app
        .store
        .books
        .iter()
        .any(|b| b.id == open.id && b.marked_read);
    let finish_banner = || {
        render_end_of_book_banner(
            "reader-finish-book-btn",
            book_already_read,
            rth,
            14.0,
            cx.listener(|this, _, _, cx| {
                this.finish_open_book(cx);
            }),
        )
    };

    let sheet: Div = match app.reader_layout {
        ReaderLayoutMode::SinglePage => {
            let mut body = div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .px(px(pad_single))
                .py(px(26.0))
                .flex()
                .flex_col()
                .gap(px(para_gap))
                .overflow_hidden();
            if let Some(slice) = pages.get(page_idx) {
                for (bi, item) in slice.items.iter().enumerate() {
                    body = body.child(render_page_item(bi, item, 660.0));
                }
            }
            if is_book_end {
                body = body.child(finish_banner());
            }
            let single_w = app
                .reader_prefs
                .page_width
                .unwrap_or(780.0)
                .clamp(480.0, 1120.0);
            div()
                .w(px(single_w))
                .max_w_full()
                .h_full()
                .rounded(px(12.0))
                .bg(rth.page())
                .border_1()
                .border_color(rth.border())
                .shadow(sheet_shadow)
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(body)
        }
        ReaderLayoutMode::ContinuousScroll => {
            let single_w = app
                .reader_prefs
                .page_width
                .unwrap_or(780.0)
                .clamp(480.0, 1120.0);
            let is_scroll_book_end = is_book_end;
            let book_already_read_c = book_already_read;
            // Virtualized variable-height list: only constructs & typesets the visible paragraphs + 360px overscan.
            let list_state = scroll_list_state.unwrap_or_else(|| {
                gpui::ListState::new(
                    chapter.blocks.len() + 2,
                    gpui::ListAlignment::Top,
                    px(360.0),
                )
            });
            let chapters_arc = Arc::clone(&open.chapters);
            let images_arc = Arc::clone(&open.images);
            let is_korean = open.lang.is_ko();
            let scroll_lang = open.lang;
            let page_header = chapter
                .page_header
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let block_count = chapter.blocks.len();
            let rth_c = *rth;
            let reader_font_c = reader_font.clone();
            let slot_fonts_c = slot_fonts.clone();
            let book_id_c = open.id.clone();
            let bookmarks_c = app.bookmarks.clone();
            let show_ruby_c = show_ruby;
            let hl_underline_c = app.reader_prefs.highlight_underline;
            let hl_statuses_c = app.reader_prefs.highlight_statuses;
            let entity_c = entity.clone();
            let hover_targets_c = hover_targets.clone();
            let knowledge_c = knowledge.clone();
            let marked_c = marked.clone();
            let user_names_c = user_names.clone();
            let active_lookup_c = active_lookup.clone();
            let active_selection_c = active_selection.clone();
            let search_norm_q_c = Arc::clone(&search_norm_q);
            let search_raw_q_c = search_raw_q.clone();
            let furigana_mode_c = furigana_mode;
            let active_search_hit_c = active_search_hit.clone();
            let search_rects_c = Rc::clone(&app.reader_search_rects);
            let revealed_spoilers_c = app.reader_revealed_spoilers.clone();
            let tts_sent_c = app.tts.current_sentence();
            let tts_para_c = app.tts.current_para();
            let vp_h = f32::from(viewport.height);
            let list_el = gpui::list(list_state, move |ix, _win, _cx| {
                let item_el: AnyElement = if ix == 0 {
                    if let Some(header) = &page_header {
                        div()
                            .pt(px(28.0))
                            .pb(px(10.0))
                            .mb(px(para_gap))
                            .border_b_1()
                            .border_color(rth_c.border())
                            .font_family(reader_font_c.clone())
                            .text_size(px(font_size + 4.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rth_c.text())
                            .child(header.clone())
                            .into_any_element()
                    } else {
                        div().h(px(28.0)).into_any_element()
                    }
                } else if ix <= block_count {
                    let blk = &chapters_arc[ch_idx].blocks[ix - 1];
                    match blk {
                        crate::store::ChapterBlock::Heading { text, start_em, .. } => div()
                            .when(scroll_lang.is_ja(), |d| d.pl(px(start_em * font_size)))
                            .pt(px(6.0))
                            .pb(px(2.0 + para_gap))
                            .font_family(reader_font_c.clone())
                            .text_size(px(font_size + 3.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rth_c.text())
                            .child(text.clone())
                            .into_any_element(),
                        crate::store::ChapterBlock::Rule => div()
                            .w_full()
                            .py(px(6.0))
                            .pb(px(6.0 + para_gap))
                            .flex()
                            .justify_center()
                            .child(div().w(px(140.0)).h(px(1.0)).bg(rth_c.border()))
                            .into_any_element(),
                        crate::store::ChapterBlock::Image { path, fit_page } => {
                            if let Some((render_img, iw, ih)) = images_arc.get(path) {
                                let cap_w = if *fit_page { 660.0 } else { 660.0 * 0.85 };
                                let cap_h = (vp_h - 210.0).clamp(240.0, 620.0);
                                let scale = (cap_w / (*iw).max(1.0))
                                    .min(cap_h / (*ih).max(1.0))
                                    .min(1.0);
                                let dw = (*iw * scale).max(60.0);
                                let dh = (*ih * scale).max(40.0);
                                div()
                                    .w_full()
                                    .py(px(6.0))
                                    .pb(px(6.0 + para_gap))
                                    .flex()
                                    .justify_center()
                                    .child(
                                        div()
                                            .rounded(px(8.0))
                                            .overflow_hidden()
                                            .border_1()
                                            .border_color(rth_c.border())
                                            .child(img(render_img.clone()).w(px(dw)).h(px(dh))),
                                    )
                                    .into_any_element()
                            } else {
                                div().h(px(para_gap)).into_any_element()
                            }
                        }
                        crate::store::ChapterBlock::Paragraph {
                            para_idx,
                            uncounted,
                            spoiler,
                        } => {
                            let p_idx = *para_idx;
                            let text = chapters_arc[ch_idx]
                                .paragraphs
                                .get(p_idx)
                                .map(String::as_str)
                                .unwrap_or("");
                            if *spoiler {
                                let revealed = revealed_spoilers_c.contains(&(ch_idx, p_idx));
                                let trans_size = (font_size * 0.80).clamp(13.5, 19.5);
                                render_spoiler_translation(
                                    ("spoiler-sc", ix),
                                    text,
                                    revealed,
                                    trans_size,
                                    scroll_lang,
                                    false,
                                    ch_idx,
                                    p_idx,
                                    &rth_c,
                                    entity_c.clone(),
                                )
                                .mb(px(para_gap))
                                .into_any_element()
                            } else {
                                let rendered = SharedString::from(text.to_owned());
                                let ja = scroll_lang.is_ja();
                                let chapter_c = &chapters_arc[ch_idx];
                                let lay = chapter_c.layout_of(p_idx);
                                let first_line_indent = if ja {
                                    chapter_c.ja_indent_em(p_idx) * font_size
                                } else if is_korean {
                                    chapter_c.ko_indent_em(p_idx, ko_indent) * font_size
                                } else if scroll_lang.is_latin() {
                                    chapter_c.latin_indent_em(p_idx) * font_size
                                } else {
                                    chapter_c.zh_indent_em(p_idx) * font_size
                                };
                                let highlights = active_lookup_c
                                    .as_ref()
                                    .filter(|a| a.chapter_idx == ch_idx && a.para_idx == p_idx)
                                    .map(|a| a.highlight_byte_ranges.clone())
                                    .unwrap_or_default();
                                let search_ranges = if search_norm_q_c.is_empty() {
                                    Vec::new()
                                } else {
                                    find_search_byte_ranges_for_lang(
                                        &rendered,
                                        &search_raw_q_c,
                                        &search_norm_q_c,
                                        scroll_lang,
                                    )
                                };
                                let search_active_range = active_search_hit_c
                                    .as_ref()
                                    .filter(|(p, _)| *p == p_idx)
                                    .and_then(|(_, r)| {
                                        let a = r.start.min(rendered.len());
                                        let b = r.end.min(rendered.len());
                                        (a < b
                                            && rendered.is_char_boundary(a)
                                            && rendered.is_char_boundary(b))
                                        .then_some(a..b)
                                    });
                                let selection_range = active_selection_c
                                    .as_ref()
                                    .filter(|s| s.chapter_idx == ch_idx && s.para_idx == p_idx)
                                    .map(ReaderSelection::byte_range)
                                    .filter(|r| r.start < r.end);
                                let word_marks = if let Some(k) = &marked_c {
                                    compute_word_marks(
                                        chapters_arc[ch_idx].original_text(p_idx, 0, &rendered),
                                        k,
                                        &user_names_c,
                                        highlight_mode,
                                        scroll_lang,
                                        match_forms,
                                    )
                                } else {
                                    Arc::new(Vec::new())
                                };
                                let tts_sent_range = tts_sent_c.as_ref().and_then(|(p, r)| {
                                    if *p != p_idx {
                                        return None;
                                    }
                                    let a = r.start.min(rendered.len());
                                    let b = r.end.min(rendered.len());
                                    (a < b
                                        && rendered.is_char_boundary(a)
                                        && rendered.is_char_boundary(b))
                                    .then_some(a..b)
                                });
                                let tts_bg =
                                    if tts_sent_range.is_none() && tts_para_c == Some(p_idx) {
                                        Some(with_alpha(hex(rth_c.cyan), 0.20))
                                    } else {
                                        None
                                    };
                                let ruby = if show_ruby_c {
                                    let full_ruby = compute_para_ruby(
                                        &rendered,
                                        chapters_arc[ch_idx].ruby_of(p_idx),
                                        knowledge_c.as_deref(),
                                        furigana_mode_c,
                                        scroll_lang,
                                    );
                                    ruby_in_slice(&full_ruby, 0, rendered.len())
                                } else {
                                    Vec::new()
                                };
                                let mut para_ink = lay
                                    .block_color
                                    .map(|c| book_text_hsla(c, rth_c.page, rth_c.dark))
                                    .unwrap_or_else(|| rth_c.ink());
                                if let Some(op) = lay.block_opacity {
                                    para_ink.a *= op;
                                }
                                let css_spans = css_spans_in_slice(
                                    chapter_c.css_spans_of(p_idx),
                                    chapter_c.links_of(p_idx),
                                    0,
                                    rendered.len(),
                                    rth_c.page,
                                    rth_c.dark,
                                    rth_c.accent(),
                                    &slot_fonts_c,
                                );
                                let links_c = chapter_c.links_of(p_idx).to_vec();
                                let saved_ranges_c = bookmarks_c
                                    .saved_passage_byte_ranges_for_para(
                                        &book_id_c, ch_idx, chapter_c, p_idx,
                                    );
                                let para_line_h = if lay.line_height > 0.0 {
                                    (font_size * lay.line_height.clamp(1.0, 3.0)).max(16.0)
                                } else {
                                    line_h
                                };
                                let block_bg = lay.block_bg.map(|c| {
                                    let mut h = book_fill_hsla(c, rth_c.dark);
                                    if let Some(op) = lay.block_opacity {
                                        h.a *= op;
                                    }
                                    h
                                });
                                let block_border = (lay.block_border_width_em > 0.0).then(|| {
                                    let bc = lay
                                        .block_border_color
                                        .map(|c| book_fill_hsla(c, rth_c.dark))
                                        .unwrap_or_else(|| rth_c.border());
                                    (bc, (lay.block_border_width_em * font_size).clamp(1.0, 4.0))
                                });
                                let block_radius =
                                    (lay.block_radius_em * font_size).clamp(0.0, 14.0);
                                let para_el = ReaderParagraph {
                                    ruby,
                                    emphasis: emphasis_in_slice(
                                        chapter_c.emphasis_of(p_idx),
                                        0,
                                        rendered.len(),
                                    ),
                                    emphasis_under: scroll_lang.is_zh(),
                                    margin_start: lay.start_em * font_size,
                                    margin_end: lay.end_em * font_size,
                                    pad_top: lay.pad_top * font_size,
                                    pad_bottom: lay.pad_bottom * font_size,
                                    quote: lay.quote,
                                    list_item: lay.list_item,
                                    side_borders: [
                                        lay.border_top > 0.0,
                                        lay.border_right > 0.0,
                                        lay.border_bottom > 0.0,
                                        lay.border_left > 0.0,
                                    ],
                                    links: links_c,
                                    saved_ranges: saved_ranges_c,
                                    saved_bg: with_alpha(
                                        hex(rth_c.yellow),
                                        if rth_c.dark { 0.22 } else { 0.28 },
                                    ),
                                    accent_color: rth_c.accent(),
                                    border_color: rth_c.border(),
                                    entity: entity_c.clone(),
                                    book_id: book_id_c.clone(),
                                    chapter_idx: ch_idx,
                                    para_idx: p_idx,
                                    byte_offset: 0,
                                    text: rendered,
                                    font_family: reader_font_c.clone(),
                                    font_weight: reader_weight,
                                    font_size: px(font_size),
                                    line_height: px(para_line_h),
                                    first_line_indent,
                                    typo_opts: para_typo_opts(
                                        typo_opts,
                                        Some(lay.align),
                                        lay.word_break,
                                        lay.hyphens,
                                    ),
                                    ink: para_ink,
                                    page_rgb: rth_c.page,
                                    dark_theme: rth_c.dark,
                                    css_spans,
                                    block_bg,
                                    block_border,
                                    block_radius,
                                    secondary_ink: rth_c.muted(),
                                    highlight_bg: with_alpha(
                                        hex(rth_c.yellow),
                                        if rth_c.dark { 0.30 } else { 0.38 },
                                    ),
                                    search_bg: with_alpha(
                                        hex(rth_c.yellow),
                                        if rth_c.dark { 0.26 } else { 0.36 },
                                    ),
                                    search_active_bg: with_alpha(
                                        hex(rth_c.orange),
                                        if rth_c.dark { 0.44 } else { 0.46 },
                                    ),
                                    search_active_border: hex(rth_c.orange),
                                    search_ranges,
                                    search_active_range,
                                    search_rects: Rc::clone(&search_rects_c),
                                    selection_bg: with_alpha(
                                        rth_c.accent(),
                                        if rth_c.dark { 0.34 } else { 0.26 },
                                    ),
                                    selection_range,
                                    tts_sent_bg: with_alpha(
                                        hex(rth_c.cyan),
                                        if rth_c.dark { 0.28 } else { 0.32 },
                                    ),
                                    tts_sent_range,
                                    word_colors: [
                                        with_alpha(hex(rth_c.words[0]), 0.72),
                                        with_alpha(hex(rth_c.words[1]), 0.72),
                                        with_alpha(hex(rth_c.words[2]), 0.78),
                                        with_alpha(hex(rth_c.words[3]), 0.68),
                                        with_alpha(hex(rth_c.words[4]), 0.55),
                                    ],
                                    highlight_underline: hl_underline_c,
                                    highlight_by_anki: highlight_mode
                                        == WordHighlightMode::ByAnkiStatus,
                                    highlight_statuses: hl_statuses_c,
                                    tts_bg,
                                    highlights,
                                    word_marks,
                                    modifier,
                                    hover_targets: hover_targets_c.clone(),
                                    reveal_bytes: None,
                                };
                                let mut wrap = div().w_full().pb(px(para_gap));
                                if *uncounted {
                                    wrap = wrap
                                        .opacity(0.68)
                                        .pl(px(10.0))
                                        .border_l_2()
                                        .border_color(rth_c.border());
                                }
                                wrap.child(para_el).into_any_element()
                            }
                        }
                    }
                } else {
                    let ent_prev = entity_c.clone();
                    let ent_next = entity_c.clone();
                    let nav_row = div()
                        .pt(px(22.0))
                        .pb(px(28.0))
                        .mt(px(10.0))
                        .border_t_1()
                        .border_color(rth_c.border())
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .id("scroll-prev-ch")
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(8.0))
                                .bg(with_alpha(rth_c.muted(), 0.12))
                                .border_1()
                                .border_color(rth_c.border())
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(if ch_idx > 0 {
                                    rth_c.text()
                                } else {
                                    rth_c.muted()
                                })
                                .when(ch_idx > 0, |d| {
                                    d.cursor(CursorStyle::PointingHand)
                                        .on_click(move |_, _, cx| {
                                            ent_prev.update(cx, |this, cx| {
                                                this.step_reader_page(-1, cx);
                                            });
                                        })
                                })
                                .child("← Previous chapter"),
                        )
                        .child(
                            div()
                                .id("scroll-next-ch")
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(8.0))
                                .bg(if ch_idx + 1 < total_chapters {
                                    with_alpha(rth_c.accent(), 0.18)
                                } else {
                                    with_alpha(rth_c.muted(), 0.12)
                                })
                                .border_1()
                                .border_color(if ch_idx + 1 < total_chapters {
                                    rth_c.accent()
                                } else {
                                    rth_c.border()
                                })
                                .text_size(gpui::rems(12.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if ch_idx + 1 < total_chapters {
                                    rth_c.accent()
                                } else {
                                    rth_c.muted()
                                })
                                .when(ch_idx + 1 < total_chapters, |d| {
                                    d.cursor(CursorStyle::PointingHand)
                                        .on_click(move |_, _, cx| {
                                            ent_next.update(cx, |this, cx| {
                                                this.step_reader_page(1, cx);
                                            });
                                        })
                                })
                                .child("Next chapter →"),
                        )
                        .into_any_element();
                    if is_scroll_book_end {
                        let ent_fin = entity_c.clone();
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(render_end_of_book_banner(
                                "reader-finish-book-scroll-btn",
                                book_already_read_c,
                                &rth_c,
                                0.0,
                                move |_, _, cx| {
                                    ent_fin.update(cx, |this, cx| {
                                        this.finish_open_book(cx);
                                    });
                                },
                            ))
                            .child(nav_row)
                            .into_any_element()
                    } else {
                        nav_row
                    }
                };
                div()
                    .w_full()
                    .px(px(pad_single))
                    .child(item_el)
                    .into_any_element()
            })
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full();

            div()
                .w(px(single_w))
                .max_w_full()
                .h_full()
                .rounded(px(12.0))
                .bg(rth.page())
                .border_1()
                .border_color(rth.border())
                .shadow(sheet_shadow)
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(list_el)
        }
        ReaderLayoutMode::TwoPageSpread => {
            let mut left_col = div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .px(px(pad_spread))
                .py(px(24.0))
                .flex()
                .flex_col()
                .gap(px(para_gap))
                .overflow_hidden();
            if let Some(slice) = pages.get(page_idx) {
                for (bi, item) in slice.items.iter().enumerate() {
                    left_col = left_col.child(render_page_item(bi, item, 520.0));
                }
            }

            let mut right_col = div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .px(px(pad_spread))
                .py(px(24.0))
                .flex()
                .flex_col()
                .gap(px(para_gap))
                .overflow_hidden();
            if let Some(slice) = pages.get(page_idx + 1) {
                for (bi, item) in slice.items.iter().enumerate() {
                    right_col = right_col.child(render_page_item(1000 + bi, item, 520.0));
                }
            }
            if is_book_end {
                right_col = right_col.child(finish_banner());
            }

            div()
                .relative()
                .w_full()
                .max_w(px(1320.0))
                .h_full()
                .rounded(px(12.0))
                .bg(rth.page())
                .border_1()
                .border_color(rth.border())
                .shadow(sheet_shadow)
                .flex()
                .overflow_hidden()
                .child(left_col)
                .child(div().w(px(28.0)).h_full().flex_none().bg(linear_gradient(
                    90.0,
                    linear_color_stop(with_alpha(gpui::black(), 0.0), 0.0),
                    linear_color_stop(
                        with_alpha(gpui::black(), if rth.dark { 0.28 } else { 0.09 }),
                        0.5,
                    ),
                )))
                .child(right_col)
        }
        ReaderLayoutMode::Vertical => {
            let vh = f32::from(viewport.height).max(520.0);
            let mscale = app.reader_prefs.margins.clamp(0.6, 1.6);
            let pad_x = (40.0 * mscale).round();
            let pad_y = (22.0 * mscale).round();
            let col_chars =
                (((vh - 140.0 - pad_y * 2.0) / (font_size * 1.12)).floor() as usize).clamp(12, 48);
            let (cell_w, _, _, col_gap) =
                VerticalPageElement::cell_metrics(font_size, app.reader_line_height);
            let col_step = (cell_w + col_gap).max(16.0);
            let avail_w =
                ((f32::from(viewport.width) - 120.0).min(1220.0) - pad_x * 2.0).max(200.0);
            let cols_per_page = (avail_w / col_step).floor().max(4.0) as usize;
            let all_columns = cached_vertical_columns(
                &open.id,
                ch_idx,
                chapter,
                col_chars,
                cols_per_page,
                marked.as_deref(),
                user_names,
                highlight_mode,
                open.lang,
                match_forms,
                VerticalTypo::of(app),
            );
            let start_col = (page_idx * cols_per_page).min(all_columns.len());
            let end_col = (start_col + cols_per_page).min(all_columns.len());
            // Room left of this page's last column for the End of Book card.
            let end_room = if end_col == start_col {
                Some(avail_w)
            } else if end_col == all_columns.len() {
                vertical_end_room(end_col - start_col, cols_per_page, col_step)
            } else {
                None
            };
            let hl_bg = with_alpha(hex(rth.yellow), if rth.dark { 0.30 } else { 0.38 });
            let active_hl = active_lookup
                .as_ref()
                .filter(|a| a.chapter_idx == ch_idx)
                .map(|a| (a.para_idx, a.highlight_byte_ranges.clone()));
            let mut search_hl: std::collections::HashMap<usize, Vec<Range<usize>>> =
                std::collections::HashMap::new();
            if !search_norm_q.is_empty() && start_col < all_columns.len() {
                for col in &all_columns[start_col..end_col] {
                    for cell in col {
                        if !search_hl.contains_key(&cell.para_idx)
                            && let Some(para_txt) = chapter.paragraphs.get(cell.para_idx)
                        {
                            let ranges = find_search_byte_ranges_for_lang(
                                para_txt,
                                &search_raw_q,
                                &search_norm_q,
                                open.lang,
                            );
                            search_hl.insert(cell.para_idx, ranges);
                        }
                    }
                }
            }
            let word_colors = [
                hex(rth.words[0]),
                hex(rth.words[1]),
                hex(rth.words[2]),
                hex(rth.words[3]),
                hex(rth.words[4]),
            ];
            let marked = chapter.layout.len().min(chapter.paragraphs.len());
            let mut visible_paras = vec![false; chapter.paragraphs.len()];
            if start_col < all_columns.len() {
                for col in &all_columns[start_col..end_col] {
                    for cell in col {
                        if let Some(slot) = visible_paras.get_mut(cell.para_idx) {
                            *slot = true;
                        }
                    }
                }
            }
            let ruby: Arc<Vec<Vec<RubySpan>>> = Arc::new(if show_ruby {
                (0..chapter.paragraphs.len())
                    .map(|p| {
                        if !visible_paras[p] {
                            return Vec::new();
                        }
                        let book_r = chapter.ruby_of(p);
                        if open.lang.is_ja() && furigana_mode != FuriganaMode::Off {
                            compute_para_ruby(
                                &chapter.paragraphs[p],
                                book_r,
                                knowledge.as_deref(),
                                furigana_mode,
                                open.lang,
                            )
                            .as_ref()
                            .clone()
                        } else {
                            book_r.to_vec()
                        }
                    })
                    .collect()
            } else {
                vec![Vec::new(); chapter.paragraphs.len()]
            });
            let emphasis: Arc<Vec<Vec<EmphasisSpan>>> = Arc::new(
                (0..marked)
                    .map(|p| chapter.emphasis_of(p).to_vec())
                    .collect(),
            );
            let css_spans: Arc<Vec<Vec<StyledTextSpan>>> = Arc::new(
                (0..marked)
                    .map(|p| {
                        let plen = chapter.paragraphs.get(p).map_or(0, String::len);
                        css_spans_in_slice(
                            chapter.css_spans_of(p),
                            chapter.links_of(p),
                            0,
                            plen,
                            rth.page,
                            rth.dark,
                            rth.accent(),
                            &slot_fonts,
                        )
                    })
                    .collect(),
            );
            let vert_links: Arc<Vec<Vec<ParaLink>>> =
                Arc::new((0..marked).map(|p| chapter.links_of(p).to_vec()).collect());
            let mut vert_saved: std::collections::HashMap<usize, Vec<(String, Range<usize>)>> =
                std::collections::HashMap::new();
            for (p, &vis) in visible_paras
                .iter()
                .enumerate()
                .take(chapter.paragraphs.len())
            {
                if !vis {
                    continue;
                }
                let ranges = app
                    .bookmarks
                    .saved_passage_byte_ranges_for_para(&open.id, ch_idx, chapter, p);
                if !ranges.is_empty() {
                    vert_saved.insert(p, ranges);
                }
            }
            let vert_blocks: Arc<Vec<ChapterBlock>> = Arc::new(chapter.blocks.clone());
            let vert_images = Arc::clone(&open.images);
            let tts_sent_hl = app.tts.current_sentence();
            let tts_para_hl = tts_sent_hl
                .is_none()
                .then(|| app.tts.current_para())
                .flatten();
            let revealed_spoilers: Arc<std::collections::HashSet<usize>> = Arc::new(
                app.reader_revealed_spoilers
                    .iter()
                    .filter(|&&(c, _)| c == ch_idx)
                    .map(|&(_, p)| p)
                    .collect(),
            );
            let vert_el = VerticalPageElement {
                ruby,
                emphasis,
                css_spans,
                links: vert_links,
                saved_hl: Arc::new(vert_saved),
                saved_bg: with_alpha(hex(rth.yellow), if rth.dark { 0.22 } else { 0.28 }),
                border_color: rth.border(),
                blocks: vert_blocks,
                images: vert_images,
                book_id: open.id.clone(),
                col_chars,
                page_rgb: rth.page,
                blur_rgb: rth.muted,
                dark_theme: rth.dark,
                revealed_spoilers,
                entity: cx.entity().clone(),
                chapter_idx: ch_idx,
                all_columns,
                col_range: start_col..end_col,
                font_family: reader_font.clone(),
                font_weight: reader_weight,
                font_size: px(font_size),
                line_height: app.effective_reader_line_height(),
                margin_scale: mscale,
                lang: open.lang,
                script_lang: open.script_lang(),
                ink: rth.ink(),
                secondary_ink: rth.muted(),
                hl_bg,
                tts_sent_bg: with_alpha(hex(rth.cyan), if rth.dark { 0.28 } else { 0.24 }),
                tts_para_bg: with_alpha(hex(rth.cyan), 0.20),
                tts_sent_hl,
                tts_para_hl,
                search_bg: with_alpha(hex(rth.yellow), if rth.dark { 0.26 } else { 0.36 }),
                search_active_bg: with_alpha(hex(rth.orange), if rth.dark { 0.44 } else { 0.46 }),
                search_hl,
                search_active_hl: active_search_hit.clone(),
                search_rects: Rc::clone(&app.reader_search_rects),
                word_colors,
                highlight_underline: app.reader_prefs.highlight_underline,
                highlight_by_anki: highlight_mode == WordHighlightMode::ByAnkiStatus,
                highlight_statuses: app.reader_prefs.highlight_statuses,
                active_hl,
                modifier: app.dict_engine.modifier,
                hover_targets: hover_targets.clone(),
            };

            div()
                .w_full()
                .max_w(px(1220.0))
                .h_full()
                .rounded(px(12.0))
                .bg(rth.page())
                .border_1()
                .border_color(rth.border())
                .shadow(sheet_shadow)
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .px(px(32.0))
                        .pt(px(12.0))
                        .flex()
                        .justify_end()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(rth.muted())
                        .child(chapter.label.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .relative()
                        .child(vert_el)
                        // Overlaid in the empty space after the text, so the
                        // columns keep their full length.
                        .when_some(end_room.filter(|_| is_book_end), |d, room| {
                            d.child(
                                div()
                                    .absolute()
                                    .left(px(pad_x))
                                    .bottom(px(pad_y + 8.0))
                                    .w(px((room - 24.0).clamp(240.0, 460.0)))
                                    .child(finish_banner()),
                            )
                        }),
                )
        }
        ReaderLayoutMode::VisualNovel => {
            let vn = &app.reader_prefs.vn;
            let slides = &app.vn_slides_cache;
            let cur_slide = slides.get(page_idx).cloned();
            let app_th = YeduTheme::for_dark(rth.dark);
            let framed = vn.style == VnStyle::Wisteria;
            let moon = vn.style == VnStyle::MoonGate;
            let accent = match vn.style {
                VnStyle::Wisteria => app_th.mauve_ink,
                VnStyle::Afterglow => app_th.yellow_ink,
                VnStyle::MoonGate => app_th.teal_ink,
            };
            let width = f32::from(viewport.width);
            let height = f32::from(viewport.height);
            let wide = width >= 820.0;
            let card_w = app
                .reader_prefs
                .page_width
                .unwrap_or((width * 0.87).min(1180.0))
                .clamp(360.0, (width - 72.0).max(360.0));
            let visible_chars = app.vn_visible_chars();
            let is_revealing = visible_chars.is_some();
            let card_hidden = app.vn_card_hidden;
            let background = app.vn_background();
            let solid = match background {
                "page" => rth.page(),
                "bar" => rth.bar(),
                _ => rth.desk(),
            };
            let scene_img = app.vn_art.scene.clone();
            let picture = |scene: Arc<gpui::RenderImage>, fit: ObjectFit, round: bool| {
                let frame = |image| {
                    img(image)
                        .size_full()
                        .when(round, |i| i.rounded_full())
                        .object_fit(if matches!(&fit, ObjectFit::Cover) {
                            ObjectFit::Cover
                        } else {
                            ObjectFit::Contain
                        })
                };
                let mut d = div().relative().size_full().overflow_hidden();
                if let Some(old) = app.vn_art.previous.as_ref() {
                    d = d
                        .child(div().absolute().inset_0().child(frame(old.clone())))
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .child(frame(scene))
                                .with_animation(
                                    ("vn-picture", app.vn_art.epoch),
                                    motion::ambient(false),
                                    |el, t| el.opacity(t),
                                ),
                        );
                } else {
                    d = d.child(frame(scene));
                }
                d
            };
            let is_cg_slide = matches!(
                cur_slide.as_ref().map(|s| &s.kind),
                Some(VnSlideKind::Image(_))
            );
            let ch_prog_frac = ((page_idx + 1) as f32 / total_pages.max(1) as f32).clamp(0.0, 1.0);

            let split = moon && wide && scene_img.is_some() && !is_cg_slide && !card_hidden;
            let ring = (width * 0.42).min((height - 210.0).max(156.0)).min(690.0);
            let card_w = if split {
                card_w.min(width * 0.45)
            } else {
                card_w
            };
            let show_labels = !subtitles && card_w > 680.0;
            // Keep the quick menu out of the stage's click-to-advance handler.
            let micro_btn = |id: &'static str, ic: Icon, tip_text: &'static str, active: bool| {
                let fg = if active { rth.accent() } else { rth.muted() };
                let hover_bg = with_alpha(rth.muted(), 0.18);
                div()
                    .id(id)
                    .min_w(px(32.0))
                    .px(px(6.0))
                    .gap(px(6.0))
                    .h(px(32.0))
                    .flex_shrink_0()
                    .rounded(px(7.0))
                    .bg(if active {
                        with_alpha(accent, 0.18)
                    } else {
                        gpui::transparent_black()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(hover_bg))
                    .tooltip(tip(tip_text, rth.dark))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(icon(ic, 17.0, active, if moon { accent } else { fg }))
                    .when(show_labels, |d| {
                        d.text_size(px(13.0))
                            .text_color(rth.subtle())
                            .child(match (id, ic) {
                                ("vn-auto", Icon::Pause) => "Pause",
                                ("vn-auto", _) => "Auto",
                                (_, Icon::List) => "Backlog",
                                (_, Icon::Play) => "Replay",
                                (_, Icon::Pause) => "Pause",
                                (_, Icon::Lightbulb) => "Translate",
                                (_, Icon::EyeSlash) => "Hide",
                                _ => "",
                            })
                    })
            };

            let mut vn_stage = div()
                .id("vn-stage-surface")
                .bg(solid)
                .overflow_hidden()
                .relative()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .when(
                    vn.placement == VnPlacement::Bottom && !card_hidden && !split && !is_cg_slide,
                    |d| d.justify_end().pb(px(25.0)),
                )
                .when(vn.click_to_advance || card_hidden, |d| {
                    d.cursor(CursorStyle::PointingHand)
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, _, _| {
                        this.vn_click_down_pos =
                            Some((f32::from(ev.position.x), f32::from(ev.position.y)));
                        this.vn_click_had_selection = this
                            .reader_selection
                            .as_ref()
                            .is_some_and(|s| !s.text.is_empty());
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseUpEvent, _, cx| {
                        let down = this.vn_click_down_pos.take();
                        let had_sel = this.vn_click_had_selection;
                        this.vn_click_had_selection = false;
                        if this.dict_engine.modifier.is_modifier_held(&ev.modifiers) {
                            return;
                        }
                        if this.popup_dismissed_at.elapsed() < Duration::from_millis(250) {
                            return;
                        }
                        if this.vn_backlog_open {
                            this.vn_backlog_open = false;
                            cx.notify();
                            return;
                        }
                        if this.vn_card_hidden {
                            this.vn_card_hidden = false;
                            cx.notify();
                            return;
                        }
                        if !this.reader_prefs.vn.click_to_advance {
                            return;
                        }
                        if this.reader_context_menu.is_some()
                            || this.active_lookup.is_some()
                            || this.reader_translation.is_some()
                        {
                            return;
                        }
                        if had_sel
                            || this
                                .reader_selection
                                .as_ref()
                                .is_some_and(|s| !s.text.is_empty())
                        {
                            return;
                        }
                        if let Some((dx0, dy0)) = down {
                            let dx = f32::from(ev.position.x) - dx0;
                            let dy = f32::from(ev.position.y) - dy0;
                            if dx * dx + dy * dy > 64.0 {
                                return;
                            }
                        }
                        this.vn_advance(cx);
                    }),
                );

            if let Some(scene) = &scene_img
                && !is_cg_slide
                && (!moon || card_hidden)
            {
                vn_stage =
                    vn_stage.child(div().absolute().inset_0().overflow_hidden().child(picture(
                        scene.clone(),
                        if card_hidden {
                            ObjectFit::Contain
                        } else {
                            ObjectFit::Cover
                        },
                        false,
                    )));
            } else if card_hidden && let Some(scene) = &scene_img {
                vn_stage = vn_stage.child(
                    img(scene.clone())
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                );
            }
            if subtitles && !card_hidden && !is_cg_slide && scene_img.is_some() {
                let fade = if vn.placement == VnPlacement::Bottom {
                    div().absolute().inset_0().bg(linear_gradient(
                        180.0,
                        linear_color_stop(with_alpha(rth.page(), 0.0), 0.23),
                        linear_color_stop(rth.page(), 0.90),
                    ))
                } else {
                    div().absolute().inset_0().bg(with_alpha(rth.page(), 0.81))
                };
                vn_stage = vn_stage.child(fade);
            }

            if card_hidden {
                vn_stage = vn_stage.child(
                    div()
                        .absolute()
                        .bottom(px(18.0))
                        .px(px(14.0))
                        .py(px(6.0))
                        .rounded_full()
                        .bg(with_alpha(rth.bar(), 0.84))
                        .border_1()
                        .border_color(rth.border())
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(rth.subtle())
                        .child("Click anywhere or press H to show text"),
                );
            } else {
                let mut col = div()
                    .relative()
                    .w(px(card_w))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .when(framed && !is_cg_slide, |d| {
                        d.rounded(px(7.0))
                            .rounded_tr(px(25.0))
                            .rounded_bl(px(25.0))
                            .border_1()
                            .border_color(with_alpha(accent, 0.74))
                            .bg(with_alpha(rth.page(), 0.94))
                            .shadow(sheet_shadow.clone())
                            .px(px(20.0))
                            .pb(px(7.0))
                            .pt(px(24.0))
                            .child(
                                div()
                                    .absolute()
                                    .inset(px(5.0))
                                    .rounded(px(6.0))
                                    .rounded_tr(px(20.0))
                                    .rounded_bl(px(20.0))
                                    .border_1()
                                    .border_color(with_alpha(accent, 0.20)),
                            )
                    })
                    .when(!framed, |d| d.px(px(8.0)).py(px(8.0)));
                let title = div()
                    .flex()
                    .gap(px(12.0))
                    .items_center()
                    .max_w_full()
                    .when(framed, |d| {
                        d.absolute()
                            .top(px(-19.0))
                            .left(px(25.0))
                            .bg(accent)
                            .px(px(19.0))
                            .h(px(38.0))
                            .rounded(px(5.0))
                            .rounded_tr(px(16.0))
                            .rounded_bl(px(16.0))
                    })
                    .when(subtitles, |d| d.justify_center())
                    .when(moon, |d| d.mb(px(14.0)))
                    .text_color(if framed { rth.page() } else { accent })
                    .text_size(px(if moon { 24.0 } else { 17.0 }))
                    .child(if framed {
                        "✿"
                    } else if moon {
                        "◯"
                    } else {
                        "✦"
                    })
                    .child(
                        div()
                            .truncate()
                            .max_w(px((card_w - 130.0).max(120.0)))
                            .child(
                                if vn.nameplates {
                                    cur_slide
                                        .as_ref()
                                        .and_then(|s| s.text())
                                        .filter(|t| !t.contains('\n'))
                                        .and_then(|t| {
                                            crate::vn::speaker(
                                                t,
                                                page_idx
                                                    .checked_sub(1)
                                                    .and_then(|i| slides.get(i))
                                                    .and_then(|s| s.text()),
                                            )
                                        })
                                } else {
                                    None
                                }
                                .unwrap_or_else(|| chapter.label.clone()),
                            ),
                    );
                if subtitles && !is_cg_slide {
                    vn_stage = vn_stage.child(
                        div()
                            .absolute()
                            .top(px(13.0))
                            .left(px(24.0))
                            .px(px(14.0))
                            .py(px(7.0))
                            .rounded(px(12.0))
                            .bg(with_alpha(solid, 0.86))
                            .child(title),
                    );
                } else if !is_cg_slide {
                    col = col.child(title);
                }

                // Ghost context lines (1–2 preceding text slides, softly dimmed & click-to-jump)
                let ctx_n = vn.context_lines.min(2) as usize;
                if ctx_n > 0 && page_idx > 0 {
                    let mut ghosts: Vec<(usize, String)> = Vec::new();
                    let mut back = page_idx;
                    while back > 0 && ghosts.len() < ctx_n {
                        back -= 1;
                        if let Some(s) = slides.get(back)
                            && let Some(t) = s.text()
                            && !t.trim().is_empty()
                        {
                            ghosts.push((back, t.to_owned()));
                        }
                    }
                    ghosts.reverse();
                    if !ghosts.is_empty() {
                        let g_total = ghosts.len();
                        let mut ghost_col = div().flex().flex_col().gap(px(6.0)).px(px(16.0));
                        for (gi, (g_idx, g_txt)) in ghosts.into_iter().enumerate() {
                            let alpha = if g_total == 2 && gi == 0 { 0.34 } else { 0.56 };
                            let hover_bg = with_alpha(rth.page(), 0.45);
                            ghost_col = ghost_col.child(
                                div()
                                    .id(("vn-ghost", g_idx))
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(8.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .opacity(alpha + 0.19)
                                    .truncate()
                                    .when(subtitles, |d| d.text_center())
                                    .hover(move |s| s.bg(hover_bg).opacity(0.92))
                                    .tooltip(tip("Click to jump back to this line", rth.dark))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_mouse_up(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.vn_jump_slide(g_idx, cx);
                                    }))
                                    .font_family(reader_font.clone())
                                    .font_weight(reader_weight)
                                    .text_size(px((app.reader_font_size * 0.84).clamp(13.0, 20.0)))
                                    .line_height(px(
                                        (app.reader_font_size * 0.84 * 1.45).clamp(19.0, 30.0)
                                    ))
                                    .text_color(rth.subtle())
                                    .child(g_txt),
                            );
                        }
                        col = col.child(ghost_col);
                    }
                }

                // Scene break ornament (`•  •  •`)
                if cur_slide.as_ref().is_some_and(|s| s.scene_break) {
                    col = col.child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(gpui::rems(13.0 / 16.0))
                            .text_color(rth.muted())
                            .child("•   •   •"),
                    );
                }

                if subtitles && !is_cg_slide {
                    col = col.child(
                        div()
                            .text_center()
                            .text_color(accent)
                            .text_size(px(14.0))
                            .child("───   ✦   ───"),
                    );
                }
                let has_spoilers = cur_slide.as_ref().is_some_and(|s| !s.spoilers().is_empty());
                let micro_bar = div()
                    .w_full()
                    .flex_shrink_0()
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(with_alpha(accent, 0.26))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .child(
                                micro_btn(
                                    "vn-btn-backlog",
                                    Icon::List,
                                    "Backlog (L)",
                                    app.vn_backlog_open,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let next = !this.vn_backlog_open;
                                        this.close_reader_overlays();
                                        this.vn_backlog_open = next;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                micro_btn(
                                    "vn-btn-replay",
                                    Icon::Play,
                                    "Speak / Replay this line (R)",
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.vn_speak_slide_idx(page_idx, cx);
                                    },
                                )),
                            )
                            .child(
                                micro_btn(
                                    "vn-btn-trans",
                                    Icon::Lightbulb,
                                    if has_spoilers {
                                        "Toggle translation spoiler (T)"
                                    } else {
                                        "Translate this line (T)"
                                    },
                                    false,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.vn_toggle_spoiler_or_translate(cx);
                                    },
                                )),
                            )
                            .child(
                                micro_btn(
                                    "vn-btn-hide",
                                    Icon::EyeSlash,
                                    "Hide text card (H)",
                                    false,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.vn_card_hidden = true;
                                        cx.notify();
                                    },
                                )),
                            ),
                    );
                let micro_bar = micro_bar.child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .items_center()
                        .child(
                            micro_btn(
                                "vn-auto",
                                if app.vn_auto.running {
                                    Icon::Pause
                                } else {
                                    Icon::Play
                                },
                                if app.vn_auto.running {
                                    "Stop auto-advance"
                                } else {
                                    "Start auto-advance"
                                },
                                app.vn_auto.running,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.vn_auto.running {
                                    this.stop_vn_auto();
                                } else {
                                    this.vn_auto.running = true;
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            micro_btn("vn-prev", Icon::CaretLeft, "Previous slide", false)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.step_reader_page(-1, cx)),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(rth.subtle())
                                .child(format!("{} / {}", page_idx + 1, total_pages)),
                        )
                        .child(
                            micro_btn("vn-next", Icon::CaretRight, "Next slide", false)
                                .on_click(cx.listener(|this, _, _, cx| this.vn_advance(cx))),
                        ),
                );

                // Main VN card (Image CG or Text/Dialogue/Heading)
                match cur_slide.as_ref().map(|s| &s.kind) {
                    Some(VnSlideKind::Image(path)) => {
                        let img_el = if let Some((img_arc, iw, ih)) = open.images.get(path) {
                            let max_w = (card_w - 40.0).max(240.0);
                            let max_h = (f32::from(viewport.height) - 240.0).clamp(200.0, 560.0);
                            let scale = (max_w / iw.max(1.0)).min(max_h / ih.max(1.0)).min(1.0);
                            div().flex().justify_center().child(
                                div()
                                    .w(px((iw * scale).max(64.0)))
                                    .h(px((ih * scale).max(64.0)))
                                    .rounded(px(10.0))
                                    .overflow_hidden()
                                    .child(picture(img_arc.clone(), ObjectFit::Contain, false)),
                            )
                        } else {
                            div()
                                .py(px(40.0))
                                .text_center()
                                .text_size(gpui::rems(13.0 / 16.0))
                                .text_color(rth.muted())
                                .child("[Illustration]")
                        };
                        col = col.child(
                            div()
                                .w_full()
                                .p(px(20.0))
                                .rounded(px(16.0))
                                .bg(rth.page())
                                .border_1()
                                .border_color(rth.border())
                                .shadow(sheet_shadow)
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .child(img_el)
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(2.0))
                                        .rounded_full()
                                        .bg(with_alpha(rth.border(), 0.4))
                                        .child(
                                            div()
                                                .h_full()
                                                .w(gpui::relative(ch_prog_frac))
                                                .rounded_full()
                                                .bg(rth.accent()),
                                        ),
                                ),
                        );
                    }
                    Some(VnSlideKind::Text {
                        text,
                        fragments,
                        is_heading,
                        is_dialogue,
                        spoilers,
                    }) => {
                        let visible_bytes =
                            visible_chars.map(|vis| crate::vn::prefix_chars(text, vis).len());
                        let max_card_h = (height - 310.0 - 38.0 * ctx_n as f32).clamp(88.0, 540.0);

                        let mut card_body = div()
                            .id(("vn-card-scroll", page_idx))
                            .w_full()
                            .max_h(px(max_card_h))
                            .overflow_y_scroll()
                            .min_h_0()
                            .px(px(if moon { 8.0 } else { 26.0 }))
                            .pt(px(5.0))
                            .pb(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(14.0));

                        if *is_heading {
                            let mut heading_opts = typo_opts;
                            heading_opts.justify = false;
                            card_body = card_body.child(
                                div()
                                    .w_full()
                                    .pb(px(10.0))
                                    .border_b_1()
                                    .border_color(with_alpha(rth.accent(), 0.35))
                                    .child(VnHeadingText {
                                        text: SharedString::from(text.clone()),
                                        font_family: reader_font.clone(),
                                        font_weight: FontWeight::SEMIBOLD,
                                        font_size: px(app.reader_font_size * 1.18),
                                        line_height: px(app.reader_font_size * 1.6),
                                        typo_opts: heading_opts,
                                        ink: rth.text(),
                                        reveal_bytes: visible_bytes,
                                    }),
                            );
                        } else {
                            for fragment in fragments {
                                let frag_reveal = crate::vn::fragment_reveal_bytes(
                                    visible_bytes,
                                    &fragment.display,
                                );
                                card_body = card_body.child(
                                    make_para(
                                        fragment.para,
                                        &text[fragment.display.clone()],
                                        fragment.source_start,
                                        false,
                                    )
                                    .reveal_bytes(frag_reveal),
                                );
                            }
                        }

                        // Attached DuChinese blurred spoilers footer inside card
                        if !spoilers.is_empty() {
                            let mut sp_box = div()
                                .pt(px(12.0))
                                .border_t_1()
                                .border_color(rth.border())
                                .flex()
                                .flex_col()
                                .gap(px(6.0));
                            let trans_size = (font_size * 0.78).clamp(13.5, 18.0);
                            for (sp_pi, sp_txt) in spoilers {
                                let revealed =
                                    app.reader_revealed_spoilers.contains(&(ch_idx, *sp_pi));
                                sp_box = sp_box.child(render_spoiler_translation(
                                    ("vn-spoiler", *sp_pi),
                                    sp_txt,
                                    revealed,
                                    trans_size,
                                    open.lang,
                                    true,
                                    ch_idx,
                                    *sp_pi,
                                    rth,
                                    cx.entity().clone(),
                                ));
                            }
                            card_body = card_body.child(sp_box);
                        }

                        // Calm advance caret once typewriter finishes (always reserve its height
                        // so finishing the reveal never shifts the card layout).
                        card_body = card_body.child(
                            div()
                                .w_full()
                                .flex()
                                .justify_end()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(with_alpha(rth.accent(), 0.72))
                                .when(is_revealing, |d| d.opacity(0.0))
                                .child("▾"),
                        );

                        if *is_dialogue && framed {
                            col = col.child(
                                div()
                                    .absolute()
                                    .right(px(24.0))
                                    .top(px(16.0))
                                    .text_size(px(19.0))
                                    .text_color(with_alpha(accent, 0.47))
                                    .child("✧  ✿"),
                            );
                        }
                        col = col.child(card_body);
                    }
                    None => {}
                }

                if is_book_end {
                    col = col.child(
                        div()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(finish_banner()),
                    );
                }

                col = col.child(micro_bar).child(
                    div()
                        .h(px(2.0))
                        .w_full()
                        .rounded_full()
                        .bg(with_alpha(accent, 0.16))
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .w(gpui::relative(ch_prog_frac))
                                .bg(accent),
                        ),
                );
                if moon
                    && !is_cg_slide
                    && let Some(scene) = scene_img
                {
                    let diameter = if split {
                        ring
                    } else {
                        (height * 0.29).min(width * 0.56)
                    };
                    let gate = div()
                        .when(app.vn_art.movable(), |gate| {
                            let release =
                                |this: &mut YeduApp,
                                 ev: &MouseUpEvent,
                                 _: &mut Window,
                                 cx: &mut Context<YeduApp>| {
                                    if this.vn_art.dragging() {
                                        this.vn_art.pan(ev.position);
                                        this.finish_gate_drag(cx);
                                        cx.stop_propagation();
                                    }
                                };
                            gate.cursor(if app.vn_art.dragging() {
                                CursorStyle::ClosedHand
                            } else {
                                CursorStyle::OpenHand
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    this.vn_click_down_pos = None;
                                    this.vn_art.begin_drag(ev.position, diameter - 30.0);
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            .on_mouse_up(MouseButton::Left, cx.listener(release))
                            .on_mouse_up_out(MouseButton::Left, cx.listener(release))
                        })
                        .size(px(diameter))
                        .flex_none()
                        .rounded_full()
                        .border_1()
                        .border_color(with_alpha(accent, 0.65))
                        .p(px(9.0))
                        .child(
                            div()
                                .size_full()
                                .rounded_full()
                                .border_1()
                                .border_color(accent)
                                .p(px(4.0))
                                .child(picture(scene, ObjectFit::Contain, true)),
                        );
                    if split {
                        vn_stage = vn_stage.child(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(38.0))
                                .child(col)
                                .child(gate),
                        );
                    } else {
                        vn_stage = vn_stage
                            .child(div().flex_1().min_h_0().flex().items_center().child(gate))
                            .child(col);
                    }
                } else {
                    vn_stage = vn_stage.child(col);
                }
            }

            div().w_full().h_full().child(vn_stage)
        }
    };

    let can_prev = ch_idx > 0 || page_idx > 0;
    let can_next = ch_idx + 1 < total_chapters || page_idx + 1 < total_pages;
    let (left_delta, right_delta, left_ok, right_ok) = if is_vertical {
        (1isize, -1isize, can_next, can_prev)
    } else {
        (-1isize, 1isize, can_prev, can_next)
    };

    div()
        .id("reader-stage-wheel")
        .flex_1()
        .min_h_0()
        .w_full()
        .when(app.reader_layout != ReaderLayoutMode::VisualNovel, |d| {
            d.px(px(14.0)).py(px(8.0)).gap(px(8.0))
        })
        .flex()
        .items_center()
        .justify_center()
        .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
            if this.reader_layout == ReaderLayoutMode::ContinuousScroll {
                this.sync_continuous_scroll_chars(true);
                return;
            }
            if !this.reader_prefs.mouse_wheel {
                return;
            }
            let now = Instant::now();
            if now.duration_since(this.reader_last_wheel_turn) < Duration::from_millis(160) {
                return;
            }
            let dy = match ev.delta {
                ScrollDelta::Lines(p) => p.y,
                ScrollDelta::Pixels(p) => f32::from(p.y) / 40.0,
            };
            if dy < -0.2 {
                this.reader_last_wheel_turn = now;
                if this.reader_layout == ReaderLayoutMode::VisualNovel {
                    this.vn_advance(cx);
                } else {
                    this.step_reader_page(1, cx);
                }
            } else if dy > 0.2 {
                this.reader_last_wheel_turn = now;
                if this.reader_layout == ReaderLayoutMode::VisualNovel {
                    this.vn_card_hidden = false;
                }
                this.step_reader_page(-1, cx);
            }
        }))
        .child(
            div()
                .id("reader-left-margin")
                .h_full()
                .flex()
                .items_center()
                .when(
                    matches!(
                        app.reader_layout,
                        ReaderLayoutMode::VisualNovel | ReaderLayoutMode::ContinuousScroll
                    ),
                    |d| d.hidden(),
                )
                .when(
                    app.reader_prefs.click_margins
                        && app.reader_layout != ReaderLayoutMode::ContinuousScroll
                        && left_ok,
                    |d| {
                        d.cursor(CursorStyle::PointingHand).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if this.popup_dismissed_at.elapsed() < Duration::from_millis(250) {
                                    return;
                                }
                                if this.reader_layout == ReaderLayoutMode::VisualNovel {
                                    if left_delta > 0 {
                                        this.vn_advance(cx);
                                    } else {
                                        this.vn_card_hidden = false;
                                        this.step_reader_page(-1, cx);
                                    }
                                } else {
                                    this.step_reader_page(left_delta, cx);
                                }
                            },
                        ))
                    },
                )
                .child(nav_arrow(
                    "reader-left-arrow",
                    Icon::CaretLeft,
                    left_ok,
                    left_delta,
                )),
        )
        .child(
            div()
                .flex_1()
                .h_full()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .child(sheet),
        )
        .child(
            div()
                .id("reader-right-margin")
                .h_full()
                .flex()
                .items_center()
                .when(
                    matches!(
                        app.reader_layout,
                        ReaderLayoutMode::VisualNovel | ReaderLayoutMode::ContinuousScroll
                    ),
                    |d| d.hidden(),
                )
                .when(
                    app.reader_prefs.click_margins
                        && app.reader_layout != ReaderLayoutMode::ContinuousScroll
                        && right_ok,
                    |d| {
                        d.cursor(CursorStyle::PointingHand).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if this.popup_dismissed_at.elapsed() < Duration::from_millis(250) {
                                    return;
                                }
                                if this.reader_layout == ReaderLayoutMode::VisualNovel {
                                    if right_delta > 0 {
                                        this.vn_advance(cx);
                                    } else {
                                        this.vn_card_hidden = false;
                                        this.step_reader_page(-1, cx);
                                    }
                                } else {
                                    this.step_reader_page(right_delta, cx);
                                }
                            },
                        ))
                    },
                )
                .child(nav_arrow(
                    "reader-right-arrow",
                    Icon::CaretRight,
                    right_ok,
                    right_delta,
                )),
        )
}

fn vertical_punct_for(ch: char, lang: Lang) -> char {
    hanstat_reading_core::typeset::vertical_punct_form_for(ch, vertical_script_lang(lang), false)
        .unwrap_or(ch)
}

#[derive(Clone)]
struct VertGlyphData {
    width: f32,
    ascent: f32,
    descent: f32,
    /// True when the glyph must be drawn rotated 90° clockwise (UAX #50 `R` or `Tr` fallback
    /// when the font has no OpenType `vert` substitution and no presentation form).
    rotate_cw: bool,
    glyphs: Vec<(gpui::FontId, gpui::GlyphId, f32, f32, bool)>,
}

/// Character, sideways flag, family, size, weight, script language (cjk fallbacks and `vert`).
type VertGlyphKey = (
    char,
    bool,
    SharedString,
    u32,
    u16,
    hanstat_reading_core::typeset::ScriptLang,
);

thread_local! {
    static VERTICAL_GLYPH_CACHE: std::cell::RefCell<std::collections::HashMap<VertGlyphKey, VertGlyphData>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

type ShapedVertGlyph = (gpui::FontId, gpui::GlyphId, f32, f32, bool);
type ShapedVertMetrics = (f32, f32, f32, Vec<ShapedVertGlyph>);

fn shape_single_vert_char(
    ch: char,
    use_vert: bool,
    font_family: &SharedString,
    font_weight: FontWeight,
    font_size: Pixels,
    script: hanstat_reading_core::typeset::ScriptLang,
    window: &mut Window,
) -> ShapedVertMetrics {
    let mut f = font(font_family.clone());
    f.weight = font_weight;
    f.fallbacks = Some(crate::icons::cjk_fallbacks_for(script));
    if use_vert {
        f.features = gpui::FontFeatures(std::sync::Arc::new(vec![("vert".into(), 1)]));
    }
    let s = if ch == '\n' || ch == '\r' {
        " ".to_owned()
    } else {
        ch.to_string()
    };
    let run = gpui::TextRun {
        len: s.len(),
        font: f,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(SharedString::from(s), font_size, &[run], None);
    let mut min_x = f32::INFINITY;
    let mut glyphs = Vec::new();
    for r in &shaped.runs {
        for g in &r.glyphs {
            let gx = f32::from(g.position.x);
            let gy = f32::from(g.position.y);
            if gx < min_x {
                min_x = gx;
            }
            glyphs.push((r.font_id, g.id, gx, gy, g.is_emoji));
        }
    }
    let base_x = if min_x.is_finite() { min_x } else { 0.0 };
    for g in &mut glyphs {
        g.2 -= base_x;
    }
    let w = (f32::from(shaped.width) - base_x).max(0.0);
    (
        w,
        f32::from(shaped.ascent),
        f32::from(shaped.descent),
        glyphs,
    )
}

fn ensure_vertical_glyphs_cached(
    cols: &[Vec<VCellBase>],
    font_family: &SharedString,
    font_weight: FontWeight,
    font_size: Pixels,
    script: hanstat_reading_core::typeset::ScriptLang,
    window: &mut Window,
) {
    let fs_key = (f32::from(font_size) * 10.0).round() as u32;
    let fw_key = font_weight.0.round() as u16;
    let mut missing_plain: Vec<char> = Vec::new();
    let mut missing_sideways: Vec<char> = Vec::new();
    let mut missing_special: Vec<char> = Vec::new();
    let mut seen: std::collections::HashSet<(char, bool)> = std::collections::HashSet::new();

    let needs_uax50_probe = |ch: char| {
        let vo = hanstat_reading_core::uax50::vo(ch);
        vo.rotates_without_vert()
            || matches!(ch, '‘' | '’' | '“' | '”' | '—' | '―' | '…' | '‥' | '─')
    };

    VERTICAL_GLYPH_CACHE.with(|c| {
        let map = c.borrow();
        for col in cols {
            for cell in col {
                if cell.tcy.is_some() {
                    continue;
                }
                let key = (
                    cell.ch,
                    cell.sideways,
                    font_family.clone(),
                    fs_key,
                    fw_key,
                    script,
                );
                if !map.contains_key(&key) && seen.insert((cell.ch, cell.sideways)) {
                    if cell.sideways {
                        missing_sideways.push(cell.ch);
                    } else if needs_uax50_probe(cell.ch) {
                        missing_special.push(cell.ch);
                    } else {
                        missing_plain.push(cell.ch);
                    }
                }
            }
        }
    });

    // 1. Batch-shape plain upright (`U` / `Tu`) characters with `vert=1` in one call.
    let mut insert_entries: Vec<(VertGlyphKey, VertGlyphData)> = Vec::new();
    if !missing_plain.is_empty() {
        let batch: String = missing_plain.iter().copied().collect();
        let runs = vertical_text_runs(&batch, font_family, font_weight, script);
        let shaped = window.text_system().shape_line(
            crate::typography::measurement_text(&SharedString::from(batch.clone())),
            font_size,
            &runs,
            None,
        );
        let ascent = f32::from(shaped.ascent);
        let descent = f32::from(shaped.descent);
        let byte_starts: Vec<(usize, char)> = batch.char_indices().collect();
        type VertGlyphRun = (gpui::FontId, gpui::GlyphId, f32, f32, bool);
        let mut per_char: Vec<(f32, f32, Vec<VertGlyphRun>)> =
            vec![(f32::INFINITY, 0.0, Vec::new()); byte_starts.len()];
        let mut ci = 0usize;
        for r in &shaped.runs {
            for g in &r.glyphs {
                while ci + 1 < byte_starts.len() && byte_starts[ci + 1].0 <= g.index {
                    ci += 1;
                }
                if ci < per_char.len() {
                    let gx = f32::from(g.position.x);
                    let gy = f32::from(g.position.y);
                    let entry = &mut per_char[ci];
                    if gx < entry.0 {
                        entry.0 = gx;
                    }
                    entry.2.push((r.font_id, g.id, gx, gy, g.is_emoji));
                }
            }
        }
        let total_w = f32::from(shaped.width);
        for i in 0..per_char.len() {
            let start_x = if per_char[i].0.is_finite() {
                per_char[i].0
            } else {
                0.0
            };
            let next_x = if i + 1 < per_char.len() && per_char[i + 1].0.is_finite() {
                per_char[i + 1].0
            } else {
                total_w
            };
            per_char[i].1 = (next_x - start_x).max(f32::from(font_size) * 0.5);
            for g in &mut per_char[i].2 {
                g.2 -= start_x;
            }
        }
        for (i, &(_, ch)) in byte_starts.iter().enumerate() {
            let (_, width, glyphs) = std::mem::replace(&mut per_char[i], (0.0, 0.0, Vec::new()));
            insert_entries.push((
                (ch, false, font_family.clone(), fs_key, fw_key, script),
                VertGlyphData {
                    width,
                    ascent,
                    descent,
                    rotate_cw: false,
                    glyphs,
                },
            ));
        }
    }

    // 2. Sideways (`vo=R`) characters: NEVER apply `vert` or presentation forms
    // (fixes invisible `()[]` and prevents double-rotation of ASCII punctuation!).
    for ch in missing_sideways {
        let (width, ascent, descent, glyphs) = shape_single_vert_char(
            ch,
            false,
            font_family,
            font_weight,
            font_size,
            script,
            window,
        );
        insert_entries.push((
            (ch, true, font_family.clone(), fs_key, fw_key, script),
            VertGlyphData {
                width,
                ascent,
                descent,
                rotate_cw: true,
                glyphs,
            },
        ));
    }

    // 3. UAX #50 `Tr` / `R` upright-slot characters (`ー`, `〜`, `「」`, `—`, `―`, `…`, `“”‘’`, `：`, `；`):
    // Prefer native OpenType `vert` first; if `vert` did not substitute the glyph (same glyph ID
    // as horizontal), fall back to `vertical_punct_form_for` (if non-tofu), else rotate 90° CW
    // per UAX #50 §3.1 Table 1!
    for ch in missing_special {
        let (hw, ha, hd, h_glyphs) = shape_single_vert_char(
            ch,
            false,
            font_family,
            font_weight,
            font_size,
            script,
            window,
        );
        let (vw, va, vd, v_glyphs) = shape_single_vert_char(
            ch,
            true,
            font_family,
            font_weight,
            font_size,
            script,
            window,
        );
        let vert_changed = !v_glyphs.is_empty()
            && (v_glyphs.len() != h_glyphs.len()
                || v_glyphs
                    .iter()
                    .zip(&h_glyphs)
                    .any(|(a, b)| a.0 != b.0 || a.1 != b.1));
        // For connecting dashes (`—`, `―`, `─`), skip gapped `︱` (`U+FE31`) and rotate 90° CW
        // when `vert` didn't substitute them so `——` / `――` join seamlessly end-to-end.
        let is_joining_dash = matches!(ch, '—' | '―' | '─');
        let data = if vert_changed {
            VertGlyphData {
                width: vw.max(f32::from(font_size) * 0.5),
                ascent: va,
                descent: vd,
                rotate_cw: false,
                glyphs: v_glyphs,
            }
        } else if !is_joining_dash
            && let Some(pf) =
                hanstat_reading_core::typeset::vertical_punct_form_for(ch, script, false)
        {
            let (pw, pa, pd, p_glyphs) = shape_single_vert_char(
                pf,
                false,
                font_family,
                font_weight,
                font_size,
                script,
                window,
            );
            let has_glyph = !p_glyphs.is_empty()
                && window
                    .text_system()
                    .typographic_bounds(p_glyphs[0].0, font_size, pf)
                    .is_ok();
            if has_glyph {
                VertGlyphData {
                    width: pw.max(f32::from(font_size) * 0.5),
                    ascent: pa,
                    descent: pd,
                    rotate_cw: false,
                    glyphs: p_glyphs,
                }
            } else {
                VertGlyphData {
                    width: hw.max(f32::from(font_size) * 0.5),
                    ascent: ha,
                    descent: hd,
                    rotate_cw: hanstat_reading_core::uax50::vo(ch).rotates_without_vert(),
                    glyphs: h_glyphs,
                }
            }
        } else {
            VertGlyphData {
                width: hw.max(f32::from(font_size) * 0.5),
                ascent: ha,
                descent: hd,
                rotate_cw: hanstat_reading_core::uax50::vo(ch).rotates_without_vert(),
                glyphs: h_glyphs,
            }
        };
        insert_entries.push((
            (ch, false, font_family.clone(), fs_key, fw_key, script),
            data,
        ));
    }

    if !insert_entries.is_empty() {
        VERTICAL_GLYPH_CACHE.with(|c| {
            let mut map = c.borrow_mut();
            if map.len() + insert_entries.len() > 8192 {
                map.clear();
            }
            for (k, v) in insert_entries {
                map.insert(k, v);
            }
        });
    }
}

type SavedHighlightMap = Arc<std::collections::HashMap<usize, Vec<(String, Range<usize>)>>>;
type ReaderImageMap = Arc<std::collections::HashMap<String, (Arc<gpui::RenderImage>, f32, f32)>>;

/// Custom single-element renderer for Vertical (`vertical-rl`) reader pages.
/// Paints all columns directly from cached glyph runs and performs O(1) coordinate hit-testing
/// instead of spawning ~900 individual character `div`s and ~1,800 mouse listeners per frame.
struct VerticalPageElement {
    entity: Entity<YeduApp>,
    chapter_idx: usize,
    all_columns: Arc<Vec<Vec<VCellBase>>>,
    col_range: Range<usize>,
    font_family: SharedString,
    font_weight: FontWeight,
    font_size: Pixels,
    line_height: f32,
    margin_scale: f32,
    lang: Lang,
    script_lang: hanstat_reading_core::typeset::ScriptLang,
    /// Each paragraph's ruby ([`crate::store::ChapterView::ruby_of`]).
    ruby: Arc<Vec<Vec<RubySpan>>>,
    /// Each paragraph's emphasis marks.
    emphasis: Arc<Vec<Vec<EmphasisSpan>>>,
    /// Each paragraph's inline EPUB CSS spans (color, background, underline, wavy, strike).
    css_spans: Arc<Vec<Vec<StyledTextSpan>>>,
    /// Each paragraph's EPUB `<a href>` links.
    links: Arc<Vec<Vec<ParaLink>>>,
    /// Inline saved passage highlights keyed by `para_idx` -> `[(passage_id, byte_range)]`.
    saved_hl: SavedHighlightMap,
    saved_bg: Hsla,
    border_color: Hsla,
    blocks: Arc<Vec<ChapterBlock>>,
    images: ReaderImageMap,
    book_id: String,
    /// Configured column capacity in cells (hanmen height for ruby clamping, JLREQ §3.3.8).
    col_chars: usize,
    page_rgb: u32,
    blur_rgb: u32,
    dark_theme: bool,
    /// Paragraph indices in `chapter_idx` whose spoiler translation is currently revealed.
    revealed_spoilers: Arc<std::collections::HashSet<usize>>,
    ink: Hsla,
    secondary_ink: Hsla,
    hl_bg: Hsla,
    tts_sent_bg: Hsla,
    tts_para_bg: Hsla,
    tts_sent_hl: Option<(usize, Range<usize>)>,
    tts_para_hl: Option<usize>,
    search_bg: Hsla,
    search_active_bg: Hsla,
    search_hl: std::collections::HashMap<usize, Vec<Range<usize>>>,
    search_active_hl: Option<(usize, Range<usize>)>,
    search_rects: MatchRects,
    word_colors: [Hsla; 5],
    highlight_underline: bool,
    highlight_by_anki: bool,
    highlight_statuses: u8,
    active_hl: Option<(usize, Vec<Range<usize>>)>,
    modifier: LookupModifier,
    hover_targets: ReaderModifierLookupTargets,
}

impl VerticalPageElement {
    fn pads(margin_scale: f32) -> (f32, f32) {
        let m = margin_scale.clamp(0.6, 1.6);
        ((40.0 * m).round(), (22.0 * m).round())
    }

    fn cell_metrics(font_size: f32, line_height: f32) -> (f32, f32, f32, f32) {
        let cell_w = font_size + 4.0;
        let cell_h = font_size * 1.08;
        let row_step = cell_h + 2.0;
        let col_gap = (font_size * (line_height - 1.05).clamp(0.35, 1.55)).max(8.0);
        (cell_w, cell_h, row_step, col_gap)
    }

    fn hit_test(
        all_columns: &[Vec<VCellBase>],
        col_range: &Range<usize>,
        bounds: Bounds<Pixels>,
        pos: gpui::Point<Pixels>,
        font_size: f32,
        line_height: f32,
        margin_scale: f32,
    ) -> Option<(VCellBase, Bounds<Pixels>)> {
        if col_range.start >= all_columns.len() {
            return None;
        }
        let cols = &all_columns[col_range.start..col_range.end.min(all_columns.len())];
        let (cell_w, cell_h, row_step, col_gap) = Self::cell_metrics(font_size, line_height);
        let (pad_x, pad_y) = Self::pads(margin_scale);
        let col_step = cell_w + col_gap;
        let right_edge = f32::from(bounds.right()) - pad_x;
        let top_edge = f32::from(bounds.origin.y) + pad_y;
        let dx = right_edge - f32::from(pos.x);
        let dy = f32::from(pos.y) - top_edge;
        if dx < 0.0 || dy < 0.0 {
            return None;
        }
        let ci = (dx / col_step).floor() as usize;
        let in_col_x = dx - (ci as f32) * col_step;
        if in_col_x > cell_w {
            return None;
        }
        let at = dy / row_step;
        let col = cols.get(ci)?;
        let cell = col
            .iter()
            .find(|c| at >= c.pos && at < c.pos + c.adv.max(0.5))?
            .clone();
        let x = right_edge - (ci as f32 + 1.0) * cell_w - (ci as f32) * col_gap;
        let y = top_edge + cell.pos * row_step;
        let h = cell.box_h(row_step, cell_h);
        let rect = Bounds::new(point(px(x), px(y)), size(px(cell_w), px(h)));
        Some((cell, rect))
    }

    /// Hit-test a spoiler paragraph in vertical mode, with slight padding around spaces and
    /// blurred cloud edges so clicking anywhere along a spoiler column toggles it cleanly.
    fn hit_test_spoiler_para(
        all_columns: &[Vec<VCellBase>],
        col_range: &Range<usize>,
        bounds: Bounds<Pixels>,
        pos: gpui::Point<Pixels>,
        font_size: f32,
        line_height: f32,
        margin_scale: f32,
    ) -> Option<usize> {
        if let Some((cell, _)) = Self::hit_test(
            all_columns,
            col_range,
            bounds,
            pos,
            font_size,
            line_height,
            margin_scale,
        ) {
            return cell.spoiler.then_some(cell.para_idx);
        }
        if col_range.start >= all_columns.len() {
            return None;
        }
        let cols = &all_columns[col_range.start..col_range.end.min(all_columns.len())];
        let (cell_w, _, row_step, col_gap) = Self::cell_metrics(font_size, line_height);
        let (pad_x, pad_y) = Self::pads(margin_scale);
        let col_step = cell_w + col_gap;
        let right_edge = f32::from(bounds.right()) - pad_x;
        let top_edge = f32::from(bounds.origin.y) + pad_y;
        let dx = right_edge - f32::from(pos.x);
        let dy = f32::from(pos.y) - top_edge;
        if dx < -font_size * 0.45 || dy < -font_size * 0.45 {
            return None;
        }
        let ci = ((dx + col_gap * 0.25).max(0.0) / col_step).floor() as usize;
        let col = cols.get(ci)?;
        let col_center_dx = (ci as f32) * col_step + cell_w * 0.5;
        if (dx - col_center_dx).abs() > cell_w * 0.5 + font_size * 0.45 {
            return None;
        }
        let at = dy / row_step;
        col.iter()
            .find(|c| c.spoiler && at >= c.pos - 0.45 && at <= c.pos + c.adv.max(0.5) + 0.45)
            .map(|c| c.para_idx)
    }

    fn cell_byte_range(cell: &VCellBase) -> Option<Range<usize>> {
        let b = cell.byte_off?;
        let len = cell
            .tcy
            .as_deref()
            .map_or_else(|| cell.ch.len_utf8(), str::len);
        Some(b..b + len)
    }

    /// Append merged highlight rectangles for one `(para_idx, range)` inside a single column.
    /// Contiguous cells belonging to `range` merge into a single rect bridging the row gap.
    #[allow(clippy::too_many_arguments)]
    fn column_range_rects(
        col: &[VCellBase],
        col_x: f32,
        top_edge: f32,
        cell_w: f32,
        cell_h: f32,
        row_step: f32,
        para_idx: usize,
        range: &Range<usize>,
        out: &mut Vec<Bounds<Pixels>>,
    ) {
        if range.start >= range.end {
            return;
        }
        let mut run: Option<(f32, f32)> = None;
        for cell in col {
            let matches = cell.para_idx == para_idx
                && Self::cell_byte_range(cell)
                    .is_some_and(|cb| cb.start < range.end && cb.end > range.start);
            if matches {
                let y0 = top_edge + cell.pos * row_step;
                let y1 = y0 + cell.box_h(row_step, cell_h);
                run = Some(match run {
                    Some((a, b)) => (a.min(y0), b.max(y1)),
                    None => (y0, y1),
                });
            } else if let Some((y0, y1)) = run.take() {
                out.push(Bounds::new(
                    point(px(col_x), px(y0)),
                    size(px(cell_w), px((y1 - y0).max(2.0))),
                ));
            }
        }
        if let Some((y0, y1)) = run {
            out.push(Bounds::new(
                point(px(col_x), px(y0)),
                size(px(cell_w), px((y1 - y0).max(2.0))),
            ));
        }
    }

    /// Append merged highlight rectangles for all non-indent cells of `para_idx` inside a column.
    /// Used as the fallback Read Aloud paragraph highlight when no narrower sentence range is active.
    #[allow(clippy::too_many_arguments)]
    fn column_para_rects(
        col: &[VCellBase],
        col_x: f32,
        top_edge: f32,
        cell_w: f32,
        cell_h: f32,
        row_step: f32,
        para_idx: usize,
        out: &mut Vec<Bounds<Pixels>>,
    ) {
        let mut run: Option<(f32, f32)> = None;
        for cell in col {
            let matches = cell.para_idx == para_idx && cell.byte_off.is_some();
            if matches {
                let y0 = top_edge + cell.pos * row_step;
                let y1 = y0 + cell.box_h(row_step, cell_h);
                run = Some(match run {
                    Some((a, b)) => (a.min(y0), b.max(y1)),
                    None => (y0, y1),
                });
            } else if let Some((y0, y1)) = run.take() {
                out.push(Bounds::new(
                    point(px(col_x), px(y0)),
                    size(px(cell_w), px((y1 - y0).max(2.0))),
                ));
            }
        }
        if let Some((y0, y1)) = run {
            out.push(Bounds::new(
                point(px(col_x), px(y0)),
                size(px(cell_w), px((y1 - y0).max(2.0))),
            ));
        }
    }

    /// Return merged per-column window-space highlight rectangles for `(para_idx, ranges)`.
    #[allow(clippy::too_many_arguments)]
    fn highlight_rects(
        all_columns: &[Vec<VCellBase>],
        col_range: &Range<usize>,
        bounds: Bounds<Pixels>,
        font_size: f32,
        line_height: f32,
        margin_scale: f32,
        para_idx: usize,
        ranges: &[Range<usize>],
    ) -> Vec<Bounds<Pixels>> {
        if col_range.start >= all_columns.len() || ranges.is_empty() {
            return Vec::new();
        }
        let cols = &all_columns[col_range.start..col_range.end.min(all_columns.len())];
        let (cell_w, cell_h, row_step, col_gap) = Self::cell_metrics(font_size, line_height);
        let (pad_x, pad_y) = Self::pads(margin_scale);
        let right_edge = f32::from(bounds.right()) - pad_x;
        let top_edge = f32::from(bounds.origin.y) + pad_y;
        let mut out = Vec::new();
        for (ci, col) in cols.iter().enumerate() {
            let col_x = right_edge - (ci as f32 + 1.0) * cell_w - (ci as f32) * col_gap;
            for range in ranges {
                Self::column_range_rects(
                    col, col_x, top_edge, cell_w, cell_h, row_step, para_idx, range, &mut out,
                );
            }
        }
        out
    }
}

impl IntoElement for VerticalPageElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for VerticalPageElement {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name(SharedString::from("reader-vertical-page")))
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();
        style.size.height = gpui::relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let cols = if self.col_range.start < self.all_columns.len() {
            &self.all_columns[self.col_range.start..self.col_range.end.min(self.all_columns.len())]
        } else {
            &[]
        };
        ensure_vertical_glyphs_cached(
            cols,
            &self.font_family,
            self.font_weight,
            self.font_size,
            self.script_lang,
            window,
        );
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let cols = if self.col_range.start < self.all_columns.len() {
            &self.all_columns[self.col_range.start..self.col_range.end.min(self.all_columns.len())]
        } else {
            &[]
        };
        let fs = f32::from(self.font_size);
        let fs_key = (fs * 10.0).round() as u32;
        let fw_key = self.font_weight.0.round() as u16;
        let (cell_w, cell_h, row_step, col_gap) = Self::cell_metrics(fs, self.line_height);
        let (pad_x, pad_y) = Self::pads(self.margin_scale);
        let right_edge = f32::from(bounds.right()) - pad_x;
        let top_edge = f32::from(bounds.origin.y) + pad_y;

        // Tate-chu-yoko cells, drawn after the glyph pass: (x, y, text).
        let mut tcy_cells: Vec<(f32, f32, Arc<str>)> = Vec::new();
        let mut hl_rects_buf: Vec<Bounds<Pixels>> = Vec::new();
        let mut col_paras: Vec<usize> = Vec::new();
        VERTICAL_GLYPH_CACHE.with(|c| {
            let map = c.borrow();
            for (ci, col) in cols.iter().enumerate() {
                let col_x = right_edge - (ci as f32 + 1.0) * cell_w - (ci as f32) * col_gap;
                if col_x + cell_w < f32::from(bounds.origin.x) {
                    break;
                }
                // Paint merged per-column highlights (Read Aloud + search + looked-up word)
                // before glyphs so multi-character runs form continuous rounded pills without cell gaps.
                let is_hidden_para = |p: usize| -> bool {
                    !self.revealed_spoilers.contains(&p)
                        && col.iter().any(|c| c.para_idx == p && c.spoiler)
                };
                if let Some((tp, tr)) = &self.tts_sent_hl
                    && !is_hidden_para(*tp)
                {
                    hl_rects_buf.clear();
                    Self::column_range_rects(
                        col,
                        col_x,
                        top_edge,
                        cell_w,
                        cell_h,
                        row_step,
                        *tp,
                        tr,
                        &mut hl_rects_buf,
                    );
                    for rect in &hl_rects_buf {
                        if rect.origin.y <= bounds.bottom() && rect.bottom() >= bounds.origin.y {
                            window.paint_quad(fill(*rect, self.tts_sent_bg).corner_radii(px(4.0)));
                        }
                    }
                } else if let Some(tp) = self.tts_para_hl
                    && !is_hidden_para(tp)
                {
                    hl_rects_buf.clear();
                    Self::column_para_rects(
                        col,
                        col_x,
                        top_edge,
                        cell_w,
                        cell_h,
                        row_step,
                        tp,
                        &mut hl_rects_buf,
                    );
                    for rect in &hl_rects_buf {
                        if rect.origin.y <= bounds.bottom() && rect.bottom() >= bounds.origin.y {
                            window.paint_quad(fill(*rect, self.tts_para_bg).corner_radii(px(4.0)));
                        }
                    }
                }
                if !self.saved_hl.is_empty() {
                    col_paras.clear();
                    for cell in col.iter() {
                        if cell.para_idx >= VERT_IMAGE {
                            continue;
                        }
                        if !col_paras.contains(&cell.para_idx) {
                            col_paras.push(cell.para_idx);
                        }
                    }
                    for &p_idx in &col_paras {
                        if let Some(entries) = self.saved_hl.get(&p_idx) {
                            for (_, range) in entries {
                                hl_rects_buf.clear();
                                Self::column_range_rects(
                                    col,
                                    col_x,
                                    top_edge,
                                    cell_w,
                                    cell_h,
                                    row_step,
                                    p_idx,
                                    range,
                                    &mut hl_rects_buf,
                                );
                                for rect in &hl_rects_buf {
                                    if rect.origin.y <= bounds.bottom()
                                        && rect.bottom() >= bounds.origin.y
                                    {
                                        window.paint_quad(
                                            fill(*rect, self.saved_bg).corner_radii(px(3.0)),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                if !self.search_hl.is_empty() {
                    col_paras.clear();
                    for cell in col.iter() {
                        if cell.spoiler && !self.revealed_spoilers.contains(&cell.para_idx) {
                            continue;
                        }
                        if !col_paras.contains(&cell.para_idx) {
                            col_paras.push(cell.para_idx);
                        }
                    }
                    for &p_idx in &col_paras {
                        if let Some(ranges) = self.search_hl.get(&p_idx) {
                            for range in ranges {
                                if self
                                    .search_active_hl
                                    .as_ref()
                                    .is_some_and(|(ap, ar)| *ap == p_idx && ar == range)
                                {
                                    continue;
                                }
                                hl_rects_buf.clear();
                                Self::column_range_rects(
                                    col,
                                    col_x,
                                    top_edge,
                                    cell_w,
                                    cell_h,
                                    row_step,
                                    p_idx,
                                    range,
                                    &mut hl_rects_buf,
                                );
                                for rect in &hl_rects_buf {
                                    if rect.origin.y <= bounds.bottom()
                                        && rect.bottom() >= bounds.origin.y
                                    {
                                        window.paint_quad(
                                            fill(*rect, self.search_bg).corner_radii(px(3.0)),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some((ap, ar)) = &self.search_active_hl
                    && !is_hidden_para(*ap)
                {
                    hl_rects_buf.clear();
                    Self::column_range_rects(
                        col,
                        col_x,
                        top_edge,
                        cell_w,
                        cell_h,
                        row_step,
                        *ap,
                        ar,
                        &mut hl_rects_buf,
                    );
                    for rect in &hl_rects_buf {
                        if rect.origin.y <= bounds.bottom() && rect.bottom() >= bounds.origin.y {
                            let clip = window.content_mask().bounds;
                            self.search_rects.borrow_mut().push((*rect, clip));
                            window.paint_quad(
                                fill(*rect, self.search_active_bg).corner_radii(px(4.0)),
                            );
                        }
                    }
                }
                if let Some((hl_p, ranges)) = &self.active_hl
                    && !is_hidden_para(*hl_p)
                {
                    for range in ranges {
                        hl_rects_buf.clear();
                        Self::column_range_rects(
                            col,
                            col_x,
                            top_edge,
                            cell_w,
                            cell_h,
                            row_step,
                            *hl_p,
                            range,
                            &mut hl_rects_buf,
                        );
                        for rect in &hl_rects_buf {
                            if rect.origin.y <= bounds.bottom() && rect.bottom() >= bounds.origin.y
                            {
                                window.paint_quad(fill(*rect, self.hl_bg).corner_radii(px(4.0)));
                            }
                        }
                    }
                }
                // Paint Gaussian cloud blur over any unrevealed spoiler words in this column.
                for blob in spoiler_vertical_blobs(
                    col,
                    col_x,
                    top_edge,
                    cell_w,
                    cell_h,
                    row_step,
                    fs,
                    &self.revealed_spoilers,
                ) {
                    if blob.rect.origin.y <= bounds.bottom()
                        && blob.rect.bottom() >= bounds.origin.y
                    {
                        let tex =
                            spoiler_blur_image(self.blur_rgb, self.dark_theme, true, blob.bucket);
                        let _ =
                            window.paint_image(blob.rect, gpui::Corners::default(), tex, 0, false);
                    }
                }
                for cell in col.iter() {
                    if cell.para_idx == VERT_RULE {
                        let col_h = (self.col_chars as f32 * row_step)
                            .min(f32::from(bounds.size.height) - pad_y * 2.0)
                            .max(40.0);
                        let line_h = col_h * 0.6;
                        let ly = top_edge + (col_h - line_h) * 0.5;
                        let lx = col_x + cell_w * 0.5;
                        window.paint_quad(fill(
                            Bounds::new(point(px(lx), px(ly)), size(px(1.5), px(line_h))),
                            self.border_color,
                        ));
                        continue;
                    }
                    if cell.para_idx == VERT_IMAGE {
                        if let Some(bi) = cell.byte_off
                            && let Some(ChapterBlock::Image { path, .. }) = self.blocks.get(bi)
                            && let Some((render_img, iw, ih)) = self.images.get(path)
                        {
                            let span_cols = (cell.pos.round() as usize).max(1);
                            let avail_w = (span_cols as f32 * (cell_w + col_gap) - col_gap)
                                .min(f32::from(bounds.size.width) - pad_x * 2.0)
                                .max(60.0);
                            let avail_h = (f32::from(bounds.size.height) - pad_y * 2.0).max(80.0);
                            let scale = (avail_w / (*iw).max(1.0))
                                .min(avail_h / (*ih).max(1.0))
                                .min(1.0);
                            let dw = (*iw * scale).max(40.0);
                            let dh = (*ih * scale).max(40.0);
                            let span_left =
                                (col_x + cell_w - avail_w).max(f32::from(bounds.origin.x) + pad_x);
                            let ix = span_left + (avail_w - dw) * 0.5;
                            let iy = top_edge + (avail_h - dh) * 0.5;
                            let rect = Bounds::new(point(px(ix), px(iy)), size(px(dw), px(dh)));
                            let _ = window.paint_image(
                                rect,
                                gpui::Corners::all(px(6.0)),
                                render_img.clone(),
                                0,
                                false,
                            );
                        }
                        continue;
                    }
                    if cell.spoiler && !self.revealed_spoilers.contains(&cell.para_idx) {
                        continue;
                    }
                    let y = top_edge + cell.pos * row_step;
                    if y > f32::from(bounds.bottom()) {
                        break;
                    }
                    // This cell's box: a full cell, or half of one.
                    let cell_h = cell.box_h(row_step, cell_h);
                    if let Some(st) = cell.mark
                        && (!self.highlight_by_anki
                            || crate::reader_state::highlight_status_visible(
                                st,
                                self.highlight_statuses,
                            ))
                    {
                        let base_col = match st {
                            Status::NotInAnki => self.word_colors[0],
                            Status::New => self.word_colors[1],
                            Status::Learning => self.word_colors[2],
                            Status::Young => self.word_colors[3],
                            Status::Mature | Status::Listed => self.word_colors[4],
                        };
                        if self.highlight_underline {
                            let mc = with_alpha(base_col, 0.78);
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(px(col_x + cell_w - 2.0), px(y)),
                                    size(px(2.0), px(cell_h)),
                                ),
                                mc,
                            ));
                        } else {
                            let mc = with_alpha(base_col, 0.22);
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(px(col_x), px(y)),
                                        size(px(cell_w), px(cell_h)),
                                    ),
                                    mc,
                                )
                                .corner_radii(px(3.0)),
                            );
                        }
                    }
                    if let Some(t) = &cell.tcy {
                        tcy_cells.push((col_x, y, t.clone()));
                        continue;
                    }
                    // Inline CSS overrides (color, opacity, background, left-side underline, strike).
                    let mut cell_ink = if cell.spoiler {
                        self.secondary_ink
                    } else {
                        self.ink
                    };
                    let mut cell_ul: Option<(Hsla, bool, bool, bool)> = None;
                    let mut cell_strike: Option<Hsla> = None;
                    if let Some(b) = cell.byte_off
                        && let Some(spans) = self.css_spans.get(cell.para_idx)
                    {
                        let mut opacity = 1.0_f32;
                        for (si, sp) in spans.iter().enumerate() {
                            if b >= sp.bytes.start && b < sp.bytes.end {
                                if let Some(bg) = sp.background {
                                    let mut bg = bg;
                                    bg.a *= sp.opacity.clamp(0.0, 1.0);
                                    window.paint_quad(
                                        fill(
                                            Bounds::new(
                                                point(px(col_x), px(y)),
                                                size(px(cell_w), px(cell_h)),
                                            ),
                                            bg,
                                        )
                                        .corner_radii(px(2.0)),
                                    );
                                }
                                if let Some(c) = sp.color {
                                    cell_ink = c;
                                }
                                opacity *= sp.opacity.clamp(0.0, 1.0);
                                let mut stroke = sp.color.unwrap_or(self.ink);
                                stroke.a *= sp.opacity.clamp(0.0, 1.0);
                                if sp.underline {
                                    let adj_top = b == sp.bytes.start
                                        && spans.iter().enumerate().any(|(j, o)| {
                                            j != si && o.underline && o.bytes.end == sp.bytes.start
                                        });
                                    let adj_bot = b + cell.ch.len_utf8() >= sp.bytes.end
                                        && spans.iter().enumerate().any(|(j, o)| {
                                            j != si && o.underline && o.bytes.start == sp.bytes.end
                                        });
                                    cell_ul = Some((stroke, sp.underline_wavy, adj_top, adj_bot));
                                }
                                if sp.strike {
                                    cell_strike = Some(stroke);
                                }
                            }
                        }
                        cell_ink.a *= opacity;
                    }
                    if cell.sideways {
                        // Turned a quarter clockwise about the cell's top: the
                        // baseline runs down the column, letter tops face
                        // right, the em box centred across the column.
                        let key = (
                            cell.ch,
                            true,
                            self.font_family.clone(),
                            fs_key,
                            fw_key,
                            self.script_lang,
                        );
                        if let Some(gd) = map.get(&key) {
                            let pivot = point(
                                px(col_x + cell_w * 0.5 - (gd.ascent - gd.descent) * 0.5),
                                px(y),
                            );
                            for &(font_id, glyph_id, rx, ry, _) in &gd.glyphs {
                                let _ = window.paint_glyph_quarter_turn(
                                    point(pivot.x + px(rx), pivot.y + px(ry)),
                                    pivot,
                                    font_id,
                                    glyph_id,
                                    self.font_size,
                                    cell_ink,
                                );
                            }
                        }
                    } else {
                        let key = (
                            cell.ch,
                            false,
                            self.font_family.clone(),
                            fs_key,
                            fw_key,
                            self.script_lang,
                        );
                        if let Some(gd) = map.get(&key) {
                            if gd.rotate_cw {
                                // UAX #50 `Tr`/`R` fallback rotation centred in the cell.
                                let pivot = point(
                                    px(col_x + cell_w * 0.5 - (gd.ascent - gd.descent) * 0.5),
                                    px(y + (cell_h - gd.width).max(0.0) * 0.5),
                                );
                                for &(font_id, glyph_id, rx, ry, _) in &gd.glyphs {
                                    let _ = window.paint_glyph_quarter_turn(
                                        point(pivot.x + px(rx), pivot.y + px(ry)),
                                        pivot,
                                        font_id,
                                        glyph_id,
                                        self.font_size,
                                        cell_ink,
                                    );
                                }
                            } else {
                                // Glyphs are placed in a full cell; a half cell keeps
                                // the inked half (`shift` moves it up).
                                let full_h = (row_step - 2.0).max(2.0);
                                let pad_top = (full_h - gd.ascent - gd.descent) * 0.5;
                                let baseline_y = y - cell.shift * row_step + pad_top + gd.ascent;
                                let gx_base = col_x + ((cell_w - gd.width) * 0.5).max(0.0);
                                for &(font_id, glyph_id, rx, ry, is_emoji) in &gd.glyphs {
                                    let pt = point(px(gx_base + rx), px(baseline_y + ry));
                                    if is_emoji {
                                        let _ = window.paint_emoji(
                                            pt,
                                            font_id,
                                            glyph_id,
                                            self.font_size,
                                        );
                                    } else {
                                        let _ = window.paint_glyph(
                                            pt,
                                            font_id,
                                            glyph_id,
                                            self.font_size,
                                            cell_ink,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    // Left-side vertical underline (CLREQ §5.6.1 专名号 / wavy 书名号甲式) & strike.
                    let rule_w = (fs * 0.065).clamp(1.0, 2.0);
                    if let Some((stroke, wavy, adj_top, adj_bot)) = cell_ul {
                        let trim_t = if adj_top { (fs * 0.0625).max(1.0) } else { 0.0 };
                        let trim_b = if adj_bot { (fs * 0.0625).max(1.0) } else { 0.0 };
                        let ux = col_x + (cell_w - fs) * 0.5 - rule_w - 1.5;
                        let uy0 = y + trim_t;
                        let uh = (cell_h - trim_t - trim_b).max(2.0);
                        if wavy {
                            let step = (fs * 0.14).clamp(2.5, 4.5);
                            let amp = (rule_w * 0.85).clamp(0.8, 1.8);
                            let mut cy = uy0;
                            let mut left_s = false;
                            while cy < uy0 + uh {
                                let sh = step.min(uy0 + uh - cy);
                                let sx = if left_s { ux - amp } else { ux + amp * 0.4 };
                                window.paint_quad(fill(
                                    Bounds::new(point(px(sx), px(cy)), size(px(rule_w), px(sh))),
                                    stroke,
                                ));
                                cy += sh;
                                left_s = !left_s;
                            }
                        } else {
                            window.paint_quad(fill(
                                Bounds::new(point(px(ux), px(uy0)), size(px(rule_w), px(uh))),
                                stroke,
                            ));
                        }
                    }
                    if let Some(stroke) = cell_strike {
                        let sx = col_x + cell_w * 0.5 - rule_w * 0.5;
                        window.paint_quad(fill(
                            Bounds::new(point(px(sx), px(y)), size(px(rule_w), px(cell_h))),
                            stroke,
                        ));
                    }
                }
            }
        });

        // Tate-chu-yoko: the run set horizontally, centred in its cell, narrowed
        // to fit one em. For `！？`/`！！`/`？？`/`？！` pairs, prefer the native 1-em
        // Unicode ligature (`⁉`/`‼`/`⁇`/`⁈`) when the font has it, else halfwidth pair.
        for (x, y, t) in tcy_cells {
            let mut f = font(self.font_family.clone());
            f.weight = self.font_weight;
            f.fallbacks = Some(crate::icons::cjk_fallbacks_for(self.script_lang));
            let shape_text = |text: &str, size: f32, window: &mut Window| {
                let run = gpui::TextRun {
                    len: text.len(),
                    font: f.clone(),
                    color: self.ink,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                window.text_system().shape_line(
                    SharedString::from(text.to_owned()),
                    px(size),
                    &[run],
                    None,
                )
            };
            let display: String = if let Some((lig, hw)) =
                hanstat_reading_core::typeset::tcy_bang_question_forms(&t)
            {
                let lig_s = lig.to_string();
                let probe = shape_text(&lig_s, fs, window);
                let has_lig = probe.runs.first().is_some_and(|r| {
                    window
                        .text_system()
                        .typographic_bounds(r.font_id, px(fs), lig)
                        .is_ok()
                });
                if has_lig { lig_s } else { hw.to_owned() }
            } else {
                t.to_string()
            };
            let mut size = fs;
            let mut shaped = shape_text(&display, size, window);
            let w = f32::from(shaped.width);
            if w > fs * 1.0 {
                size = (fs * fs / w).max(fs * 0.5);
                shaped = shape_text(&display, size, window);
            }
            let w = f32::from(shaped.width);
            let line_h = cell_h;
            let _ = shaped.paint(
                point(px(x + (cell_w - w) * 0.5), px(y + (cell_h - line_h) * 0.5)),
                px(line_h),
                window,
                cx,
            );
        }

        // Ruby in the gap to the right of each column; the columns themselves
        // are laid out as without it.
        if self.ruby.iter().any(|r| !r.is_empty())
            && let Some(rs) = ruby_size(fs, col_gap + 2.0)
        {
            let mut f = font(self.font_family.clone());
            f.fallbacks = Some(crate::icons::cjk_fallbacks_for(self.script_lang));
            f.features = gpui::FontFeatures(Arc::new(vec![("vert".into(), 1)]));
            let ink = with_alpha(self.ink, 0.9);
            let gen_ink = with_alpha(self.secondary_ink, 0.9);
            let hanmen_top = top_edge;
            let hanmen_bot = (top_edge + self.col_chars as f32 * row_step)
                .min(f32::from(bounds.bottom()) - pad_y);
            for (ci, col) in cols.iter().enumerate() {
                let col_x = right_edge - (ci as f32 + 1.0) * cell_w - (ci as f32) * col_gap;
                // Runs of cells under one ruby span: (span, first row, last row).
                let mut runs: Vec<(&RubySpan, usize, usize)> = Vec::new();
                for (ri, cell) in col.iter().enumerate() {
                    if cell.spoiler && !self.revealed_spoilers.contains(&cell.para_idx) {
                        continue;
                    }
                    let Some(b) = cell.byte_off else { continue };
                    let Some(span) = self.ruby.get(cell.para_idx).and_then(|spans| {
                        spans.iter().find(|r| b >= r.bytes.start && b < r.bytes.end)
                    }) else {
                        continue;
                    };
                    match runs.last_mut() {
                        Some((s, _, last)) if std::ptr::eq(*s, span) && *last + 1 == ri => {
                            *last = ri;
                        }
                        _ => runs.push((span, ri, ri)),
                    }
                }
                if runs.is_empty() {
                    continue;
                }
                // Each run's part of its reading: all of it, or in proportion to
                // the base bytes in this column when the base breaks across columns.
                let mut parts: Vec<(Vec<char>, bool)> = Vec::with_capacity(runs.len());
                let mut placed_runs: Vec<RubyRun> = Vec::with_capacity(runs.len());
                for &(span, first, last) in &runs {
                    let text: Vec<char> = span.text.chars().collect();
                    let span_len = span.bytes.len().max(1) as f32;
                    let at = |cell: &VCellBase, end: bool| {
                        let cb = Self::cell_byte_range(cell);
                        let b = if end {
                            cb.map_or(span.bytes.end, |r| r.end)
                        } else {
                            cb.map_or(span.bytes.start, |r| r.start)
                        };
                        (((b.saturating_sub(span.bytes.start)) as f32 / span_len)
                            * text.len() as f32)
                            .round() as usize
                    };
                    let from = at(&col[first], false).min(text.len());
                    let to = at(&col[last], true).clamp(from, text.len());
                    let part = text[from..to].to_vec();
                    let part_str: String = part.iter().collect();
                    // The base's em box: the glyph is centred in its cell.
                    let b0 = top_edge + col[first].pos * row_step + (cell_h - fs) * 0.5;
                    let b1 = top_edge + (col[last].pos + col[last].adv) * row_step
                        - (row_step - cell_h)
                        - (cell_h - fs) * 0.5;
                    let mut rr = if hanstat_reading_core::typeset::is_pinyin_reading(&part_str) {
                        RubyRun::pinyin(b0, b1, vec![rs; part.len()])
                    } else {
                        RubyRun::kana(b0, b1, vec![rs; part.len()])
                    };
                    // JLREQ §3.3.8: disallow ruby overhang onto adjacent kanji (cl-19);
                    // cap overhang onto kana/punctuation to 0.5 em (1 ruby char).
                    if first > 0 && hanstat_reading_core::chars::is_han(col[first - 1].ch) {
                        rr.max_overhang_l = 0.0;
                    } else if first > 0 {
                        rr.max_overhang_l = rs;
                    }
                    if last + 1 < col.len() && hanstat_reading_core::chars::is_han(col[last + 1].ch)
                    {
                        rr.max_overhang_r = 0.0;
                    } else if last + 1 < col.len() {
                        rr.max_overhang_r = rs;
                    }
                    placed_runs.push(rr);
                    parts.push((part, span.generated));
                }
                let placed = place_ruby(&placed_runs, hanmen_top, hanmen_bot);
                // Right of the base's em box, 1 px off it.
                let x = col_x + (cell_w + fs) * 0.5 + 1.0;
                for (pos, (part, generated)) in placed.iter().zip(&parts) {
                    let color = if *generated { gen_ink } else { ink };
                    for (y, ch) in pos.iter().zip(part) {
                        let t = ch.to_string();
                        let run = gpui::TextRun {
                            len: t.len(),
                            font: f.clone(),
                            color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let shaped = window.text_system().shape_line(
                            SharedString::from(t),
                            px(rs),
                            &[run],
                            None,
                        );
                        let w = f32::from(shaped.width);
                        let _ = shaped.paint(
                            point(px(x + (rs - w).max(0.0) * 0.5), px(*y)),
                            px(rs),
                            window,
                            cx,
                        );
                    }
                }
            }
        }

        // Emphasis marks (傍点) beside each character, right unless the book
        // says left (or ruby already occupies the right side, JLREQ §3.3.9);
        // in the column gap, so the columns do not move.
        if self.emphasis.iter().any(|e| !e.is_empty())
            && let Some(ms) = ruby_size(fs, col_gap + 2.0)
        {
            let mut f = font(self.font_family.clone());
            f.fallbacks = Some(crate::icons::cjk_fallbacks_for(self.script_lang));
            let default_ink = with_alpha(self.ink, 0.9);
            let chinese = self.lang.is_zh();
            for (ci, col) in cols.iter().enumerate() {
                let col_x = right_edge - (ci as f32 + 1.0) * cell_w - (ci as f32) * col_gap;
                for cell in col.iter() {
                    if cell.para_idx == VERT_RULE {
                        let col_h = (self.col_chars as f32 * row_step)
                            .min(f32::from(bounds.size.height) - pad_y * 2.0)
                            .max(40.0);
                        let line_h = col_h * 0.6;
                        let ly = top_edge + (col_h - line_h) * 0.5;
                        let lx = col_x + cell_w * 0.5;
                        window.paint_quad(fill(
                            Bounds::new(point(px(lx), px(ly)), size(px(1.5), px(line_h))),
                            self.border_color,
                        ));
                        continue;
                    }
                    if cell.para_idx == VERT_IMAGE {
                        if let Some(bi) = cell.byte_off
                            && let Some(ChapterBlock::Image { path, .. }) = self.blocks.get(bi)
                            && let Some((render_img, iw, ih)) = self.images.get(path)
                        {
                            let span_cols = (cell.pos.round() as usize).max(1);
                            let avail_w = (span_cols as f32 * (cell_w + col_gap) - col_gap)
                                .min(f32::from(bounds.size.width) - pad_x * 2.0)
                                .max(60.0);
                            let avail_h = (f32::from(bounds.size.height) - pad_y * 2.0).max(80.0);
                            let scale = (avail_w / (*iw).max(1.0))
                                .min(avail_h / (*ih).max(1.0))
                                .min(1.0);
                            let dw = (*iw * scale).max(40.0);
                            let dh = (*ih * scale).max(40.0);
                            let span_left =
                                (col_x + cell_w - avail_w).max(f32::from(bounds.origin.x) + pad_x);
                            let ix = span_left + (avail_w - dw) * 0.5;
                            let iy = top_edge + (avail_h - dh) * 0.5;
                            let rect = Bounds::new(point(px(ix), px(iy)), size(px(dw), px(dh)));
                            let _ = window.paint_image(
                                rect,
                                gpui::Corners::all(px(6.0)),
                                render_img.clone(),
                                0,
                                false,
                            );
                        }
                        continue;
                    }
                    if cell.spoiler && !self.revealed_spoilers.contains(&cell.para_idx) {
                        continue;
                    }
                    let Some(b) = cell.byte_off else { continue };
                    if !takes_emphasis(cell.ch) {
                        continue;
                    }
                    let Some(span) = self.emphasis.get(cell.para_idx).and_then(|spans| {
                        spans.iter().find(|e| b >= e.bytes.start && b < e.bytes.end)
                    }) else {
                        continue;
                    };
                    let mark = span.mark.mark_for(true, chinese).to_owned();
                    if mark.is_empty() {
                        continue;
                    }
                    let ink = span
                        .color
                        .map(|c| with_alpha(book_text_hsla(c, self.page_rgb, self.dark_theme), 0.9))
                        .unwrap_or(default_ink);
                    let run = gpui::TextRun {
                        len: mark.len(),
                        font: f.clone(),
                        color: ink,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let shaped = window.text_system().shape_line(
                        SharedString::from(mark.clone()),
                        px(ms),
                        &[run],
                        None,
                    );
                    let has_ruby = self.ruby.get(cell.para_idx).is_some_and(|spans| {
                        spans.iter().any(|r| b >= r.bytes.start && b < r.bytes.end)
                    });
                    // Avoid ruby+emphasis collision (JLREQ §3.3.9): move emphasis to the left side
                    // if ruby already sits on the right side of this character.
                    let on_left = span.left || has_ruby;
                    let x = if on_left {
                        col_x + (cell_w - fs) * 0.5 - 1.0 - ms * 0.5
                    } else {
                        col_x + (cell_w + fs) * 0.5 + 1.0 + ms * 0.5
                    };
                    let y = top_edge + (cell.pos + cell.adv * 0.5) * row_step
                        - (row_step - cell_h) * 0.5;
                    paint_mark_centred(&shaped, &mark, ms, x, y, window, cx);
                }
            }
        }

        // Two O(1) window mouse listeners total instead of ~1,800 per-cell listeners.
        let lh = self.line_height;
        let ms = self.margin_scale;
        let ruby_right = if (self.ruby.iter().any(|r| !r.is_empty())
            || self.emphasis.iter().any(|e| e.iter().any(|s| !s.left)))
            && let Some(rs) = ruby_size(fs, col_gap + 2.0)
        {
            ((cell_w + fs) * 0.5 + 1.0 + rs - cell_w).max(0.0)
        } else {
            0.0
        };
        self.hover_targets.register_vertical(
            hitbox.clone(),
            bounds,
            self.chapter_idx,
            Arc::clone(&self.all_columns),
            self.col_range.clone(),
            fs,
            lh,
            ms,
            ruby_right,
        );
        let hb_hover = hitbox.clone();
        let ent_hover = self.entity.clone();
        let cols_hover = Arc::clone(&self.all_columns);
        let range_hover = self.col_range.clone();
        let revealed_hover = Arc::clone(&self.revealed_spoilers);
        let ch_idx = self.chapter_idx;
        let modifier = self.modifier;
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase != gpui::DispatchPhase::Bubble || !hb_hover.is_hovered(window) {
                return;
            }
            let watch_auto_hide = {
                let app_r = ent_hover.read(cx);
                app_r.dict_engine.config.auto_hide && app_r.active_lookup.is_some()
            };
            if !modifier.is_held(&ev.modifiers) && !watch_auto_hide {
                return;
            }
            let Some((cell, cell_rect)) =
                Self::hit_test(&cols_hover, &range_hover, bounds, ev.position, fs, lh, ms)
            else {
                return;
            };
            if cell.spoiler && !revealed_hover.contains(&cell.para_idx) {
                return;
            }
            let Some(byte_idx) = cell.byte_off else {
                return;
            };
            let p_idx = cell.para_idx;
            let mod_held = modifier.is_held(&ev.modifiers);
            let anchor = LookupAnchor::vertical(
                Arc::clone(&cols_hover),
                range_hover.clone(),
                bounds,
                fs,
                lh,
                ms,
                ruby_right,
            );
            ent_hover.update(cx, |this, cx| {
                this.note_pointer_on_text(ev.position);
                if !mod_held || this.popup_resize_drag.is_some() {
                    return;
                }
                if let Some(cur) = &this.active_lookup
                    && cur.chapter_idx == ch_idx
                    && cur.para_idx == p_idx
                    && cur.byte_start == byte_idx
                {
                    return;
                }
                let Some(text) = this
                    .store
                    .open_book
                    .as_ref()
                    .and_then(|b| b.chapters.get(ch_idx))
                    .and_then(|c| c.paragraphs.get(p_idx))
                    .cloned()
                else {
                    return;
                };
                this.schedule_or_trigger_reader_hover_lookup(
                    ch_idx,
                    p_idx,
                    0,
                    byte_idx,
                    &text,
                    cell_rect,
                    Some(anchor),
                    cx,
                );
            });
        });

        let hb_rc = hitbox.clone();
        let ent_rc = self.entity.clone();
        let cols_rc = Arc::clone(&self.all_columns);
        let range_rc = self.col_range.clone();
        let revealed_rc = Arc::clone(&self.revealed_spoilers);
        let links_rc = Arc::clone(&self.links);
        let saved_rc = Arc::clone(&self.saved_hl);
        let book_id_rc = self.book_id.clone();
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            if phase != gpui::DispatchPhase::Bubble || !hb_rc.is_hovered(window) {
                return;
            }
            if ev.button == MouseButton::Left {
                if let Some(p_idx) = Self::hit_test_spoiler_para(
                    &cols_rc,
                    &range_rc,
                    bounds,
                    ev.position,
                    fs,
                    lh,
                    ms,
                ) {
                    cx.stop_propagation();
                    ent_rc.update(cx, |this, cx| {
                        let key = (ch_idx, p_idx);
                        if !this.reader_revealed_spoilers.remove(&key) {
                            this.reader_revealed_spoilers.insert(key);
                        }
                        cx.notify();
                    });
                    return;
                }
                if let Some((cell, _)) =
                    Self::hit_test(&cols_rc, &range_rc, bounds, ev.position, fs, lh, ms)
                    && let Some(boff) = cell.byte_off
                    && cell.para_idx < VERT_IMAGE
                {
                    if let Some(lk) = links_rc
                        .get(cell.para_idx)
                        .and_then(|v| {
                            v.iter()
                                .find(|l| boff >= l.bytes.start && boff < l.bytes.end)
                        })
                        .cloned()
                    {
                        cx.stop_propagation();
                        ent_rc.update(cx, |this, cx| {
                            this.jump_to_epub_link(
                                Some(lk.spine),
                                lk.fragment.as_deref(),
                                None,
                                cx,
                            );
                        });
                        return;
                    }
                    if let Some((item_id, _)) = saved_rc
                        .get(&cell.para_idx)
                        .and_then(|v| v.iter().find(|(_, r)| boff >= r.start && boff < r.end))
                        .cloned()
                    {
                        let bid = book_id_rc.clone();
                        cx.stop_propagation();
                        ent_rc.update(cx, |this, cx| {
                            this.open_saved_item_note_editor(bid, item_id, false, cx);
                        });
                        return;
                    }
                }
                return;
            }
            if ev.button != MouseButton::Right {
                return;
            }
            let Some((cell, _)) =
                Self::hit_test(&cols_rc, &range_rc, bounds, ev.position, fs, lh, ms)
            else {
                return;
            };
            if cell.spoiler && !revealed_rc.contains(&cell.para_idx) {
                return;
            }
            let p_idx = cell.para_idx;
            let boff = cell.byte_off;
            let pos = ev.position;
            ent_rc.update(cx, |this, cx| {
                let para_text = this
                    .store
                    .open_book
                    .as_ref()
                    .and_then(|b| b.chapters.get(ch_idx))
                    .and_then(|c| c.paragraphs.get(p_idx))
                    .cloned()
                    .unwrap_or_default();
                let (sent, ctx_opt) = sentence_and_context_at(&para_text, boff);
                if !sent.is_empty() {
                    this.reader_context_menu = Some(ReaderContextMenu {
                        position: pos,
                        para_idx: p_idx,
                        text: sent,
                        context: ctx_opt,
                    });
                    cx.notify();
                }
            });
        });
    }
}

/// Custom GPUI paragraph element powered by our CLREQ/KLREQ print-grade East Asian
/// typography engine (`crate::typography`), with exact character-level Shift-hover lookup,
/// word-status underlines, drag text selection, and right-click context menu.
struct ReaderParagraph {
    entity: Entity<YeduApp>,
    book_id: String,
    chapter_idx: usize,
    para_idx: usize,
    byte_offset: usize,
    text: SharedString,
    font_family: SharedString,
    font_weight: FontWeight,
    font_size: Pixels,
    line_height: Pixels,
    first_line_indent: f32,
    typo_opts: TypographyOpts,
    ink: Hsla,
    page_rgb: u32,
    dark_theme: bool,
    secondary_ink: Hsla,
    highlight_bg: Hsla,
    search_bg: Hsla,
    search_active_bg: Hsla,
    search_active_border: Hsla,
    search_ranges: Vec<Range<usize>>,
    search_active_range: Option<Range<usize>>,
    search_rects: MatchRects,
    selection_bg: Hsla,
    selection_range: Option<Range<usize>>,
    tts_sent_bg: Hsla,
    tts_sent_range: Option<Range<usize>>,
    word_colors: [Hsla; 5],
    highlight_underline: bool,
    highlight_by_anki: bool,
    highlight_statuses: u8,
    tts_bg: Option<Hsla>,
    highlights: Vec<Range<usize>>,
    word_marks: Arc<Vec<WordMark>>,
    /// Ruby over this slice of the paragraph, byte ranges relative to `text`.
    ruby: Vec<RubySpan>,
    /// Emphasis marks over this slice, as `ruby`.
    emphasis: Vec<EmphasisSpan>,
    /// Marks go under the text unless the book says (Chinese, CLREQ);
    /// over it otherwise.
    emphasis_under: bool,
    /// The book's inline start and end margins, px (Japanese books).
    margin_start: f32,
    margin_end: f32,
    /// Block vertical padding in px (`ChapterDetails` `pad_top`/`pad_bottom`).
    pad_top: f32,
    pad_bottom: f32,
    /// Blockquote accent bar and list item bullet markers.
    quote: bool,
    list_item: bool,
    /// Per-side CSS borders `[top, right, bottom, left]`.
    side_borders: [bool; 4],
    /// Internal/external EPUB `<a href>` links inside this slice.
    links: Vec<ParaLink>,
    /// Inline saved passage highlights `(passage_id, byte_range_in_slice)`.
    saved_ranges: Vec<(String, Range<usize>)>,
    saved_bg: Hsla,
    accent_color: Hsla,
    border_color: Hsla,
    /// Inline EPUB CSS visual spans (colours flipped via `BookColors` on dark themes).
    css_spans: Vec<StyledTextSpan>,
    /// Optional EPUB block background colour (dark-theme adjusted).
    block_bg: Option<Hsla>,
    /// Optional EPUB block border `(color, width_px)` (dark-theme adjusted).
    block_border: Option<(Hsla, f32)>,
    /// Block border radius in px.
    block_radius: f32,
    modifier: LookupModifier,
    hover_targets: ReaderModifierLookupTargets,
    /// Optional UTF-8 byte prefix cutoff for paint-time VN typewriter reveal.
    /// Layout always runs on the full `text` so line breaks and height never jump.
    reveal_bytes: Option<usize>,
}

/// Pre-laid-out VN heading element that reveals characters at paint time without shifting layout.
struct VnHeadingText {
    text: SharedString,
    font_family: SharedString,
    font_weight: FontWeight,
    font_size: Pixels,
    line_height: Pixels,
    typo_opts: TypographyOpts,
    ink: Hsla,
    reveal_bytes: Option<usize>,
}

impl IntoElement for VnHeadingText {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for VnHeadingText {
    type RequestLayoutState = ();
    type PrepaintState = Arc<TypesetParagraph>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let text = self.text.clone();
        let font_family = self.font_family.clone();
        let font_weight = self.font_weight;
        let font_size = self.font_size;
        let line_height = self.line_height;
        let opts = self.typo_opts;

        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();

        let layout_id =
            window.request_measured_layout(style, move |known, available, window, cx| {
                let wrap_w = match known.width {
                    Some(w) => w,
                    None => match available.width {
                        AvailableSpace::Definite(w) => w,
                        AvailableSpace::MinContent => px(120.0),
                        AvailableSpace::MaxContent => px(640.0),
                    },
                }
                .max(px(80.0));
                let mut f = font(font_family.clone());
                f.weight = font_weight;
                f.fallbacks = Some(typo_fallbacks(opts));
                let ts = typeset_paragraph_cached(
                    &text,
                    &font_family,
                    f,
                    font_size,
                    line_height,
                    f32::from(wrap_w),
                    0.0,
                    opts,
                    &[],
                    window,
                    cx,
                );
                size(wrap_w, ts.height().max(line_height))
            });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let wrap_w = f32::from(bounds.size.width).max(80.0);
        let mut f = font(self.font_family.clone());
        f.weight = self.font_weight;
        f.fallbacks = Some(typo_fallbacks(self.typo_opts));
        typeset_paragraph_cached(
            &self.text,
            &self.font_family,
            f,
            self.font_size,
            self.line_height,
            wrap_w,
            0.0,
            self.typo_opts,
            &[],
            window,
            cx,
        )
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        typeset: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        typeset.paint_prefix(bounds.origin, self.ink, self.reveal_bytes, window);
    }
}

fn color32_to_argb(c: hanstat_reading_core::style::Color32) -> u32 {
    ((c.a() as u32) << 24) | ((c.r() as u32) << 16) | ((c.g() as u32) << 8) | (c.b() as u32)
}

fn book_text_hsla(c: hanstat_reading_core::style::Color32, page_rgb: u32, dark: bool) -> Hsla {
    let adjusted = hanstat_reading_core::theme::book_text_argb(
        color32_to_argb(c),
        0xff00_0000 | (page_rgb & 0x00ff_ffff),
        dark,
    );
    argb_to_hsla(adjusted)
}

fn book_fill_hsla(c: hanstat_reading_core::style::Color32, dark: bool) -> Hsla {
    let adjusted = hanstat_reading_core::theme::book_fill_argb(color32_to_argb(c), dark);
    argb_to_hsla(adjusted)
}

#[allow(clippy::too_many_arguments)]
fn css_spans_in_slice(
    spans: &[InlineCssSpan],
    links: &[ParaLink],
    start: usize,
    len: usize,
    page_rgb: u32,
    dark: bool,
    accent: Hsla,
    slot_fonts: &[SharedString; 3],
) -> Vec<StyledTextSpan> {
    let mut out: Vec<StyledTextSpan> = spans
        .iter()
        .filter_map(|sp| {
            let s = sp.bytes.start.max(start);
            let end = sp.bytes.end.min(start + len);
            let font_family = match sp.family {
                1 => Some(slot_fonts[0].clone()),
                2 => Some(slot_fonts[1].clone()),
                3 => Some(slot_fonts[2].clone()),
                _ => None,
            };
            (s < end).then(|| StyledTextSpan {
                bytes: s - start..end - start,
                color: sp.color.map(|c| book_text_hsla(c, page_rgb, dark)),
                background: sp.background.map(|c| book_fill_hsla(c, dark)),
                underline: sp.underline,
                underline_wavy: sp.underline_wavy,
                strike: sp.strike,
                italic: sp.italic,
                bold: sp.bold,
                small_caps: sp.small_caps,
                opacity: sp.opacity,
                valign: sp.valign,
                font_family,
            })
        })
        .collect();
    for lk in links {
        let s = lk.bytes.start.max(start);
        let end = lk.bytes.end.min(start + len);
        if s < end {
            out.push(StyledTextSpan {
                bytes: s - start..end - start,
                color: Some(accent),
                background: None,
                underline: true,
                underline_wavy: false,
                strike: false,
                italic: false,
                bold: false,
                small_caps: false,
                opacity: 1.0,
                valign: 0,
                font_family: None,
            });
        }
    }
    out
}

/// The ruby spans that fall in `start..start + len` of a paragraph, made
/// relative to that slice (a paragraph split across pages).
fn ruby_in_slice(spans: &[RubySpan], start: usize, len: usize) -> Vec<RubySpan> {
    spans
        .iter()
        .filter_map(|r| {
            let s = r.bytes.start.max(start);
            let e = r.bytes.end.min(start + len);
            (s < e).then(|| RubySpan {
                bytes: s - start..e - start,
                text: r.text.clone(),
                generated: r.generated,
            })
        })
        .collect()
}

/// The emphasis spans in `start..start + len`, relative to that slice.
fn emphasis_in_slice(spans: &[EmphasisSpan], start: usize, len: usize) -> Vec<EmphasisSpan> {
    spans
        .iter()
        .filter_map(|e| {
            let s = e.bytes.start.max(start);
            let end = e.bytes.end.min(start + len);
            (s < end).then(|| EmphasisSpan {
                bytes: s - start..end - start,
                ..e.clone()
            })
        })
        .collect()
}

/// A paragraph's typesetting options with the book's alignment (`None`:
/// the reader's own, as for Chinese and Korean).
/// The fallback chain for paragraphs set with `opts`.
fn typo_fallbacks(opts: TypographyOpts) -> gpui::FontFallbacks {
    use hanstat_reading_core::typeset::ScriptLang;
    let script = if opts.japanese {
        ScriptLang::Ja
    } else if opts.korean {
        ScriptLang::Ko
    } else if opts.traditional {
        ScriptLang::ZhHant
    } else {
        ScriptLang::ZhHans
    };
    crate::icons::cjk_fallbacks_for(script)
}

fn para_typo_opts(
    mut opts: TypographyOpts,
    align: Option<ParaAlign>,
    word_break: Option<hanstat_reading_core::style::WordBreak>,
    hyphens: Option<hanstat_reading_core::style::Hyphens>,
) -> TypographyOpts {
    match align {
        Some(ParaAlign::End) => opts.end_aligned = true,
        Some(ParaAlign::Center) => opts.centered = true,
        _ => {}
    }
    if opts.korean {
        match word_break {
            Some(hanstat_reading_core::style::WordBreak::KeepAll) => {
                opts.ko_breaks = crate::typography::KoBreaks::Words;
            }
            Some(hanstat_reading_core::style::WordBreak::BreakAll) => {
                opts.ko_breaks = crate::typography::KoBreaks::Syllables;
            }
            _ => {}
        }
    }
    if let (Some(latin), Some(h)) = (opts.latin.as_mut(), hyphens) {
        latin.hyphenate = match h {
            hanstat_reading_core::style::Hyphens::None => {
                hanstat_reading_core::typeset::HyphenationMode::Off
            }
            hanstat_reading_core::style::Hyphens::Manual => {
                hanstat_reading_core::typeset::HyphenationMode::Manual
            }
            hanstat_reading_core::style::Hyphens::Auto => {
                hanstat_reading_core::typeset::HyphenationMode::Auto
            }
        };
    }
    opts
}

/// Paints a one-character `shaped` mark of `size` with its ink centred on
/// `(cx, cy)`: marks (﹅, ●, △) sit anywhere in their em box, and the box
/// differs by font, so centring the box leaves them off centre.
fn paint_mark_centred(
    shaped: &gpui::ShapedLine,
    mark: &str,
    size: f32,
    cx: f32,
    cy: f32,
    window: &mut Window,
    app: &mut App,
) {
    let asc = f32::from(shaped.ascent);
    let desc = f32::from(shaped.descent);
    let baseline = (size - (asc + desc)) * 0.5 + asc;
    let ink = shaped
        .runs
        .first()
        .zip(mark.chars().next())
        .and_then(|(run, ch)| {
            window
                .text_system()
                .typographic_bounds(run.font_id, px(size), ch)
                .ok()
        })
        .filter(|b| b.size.width > px(0.0) && b.size.height > px(0.0));
    // The bounds are y-up from the baseline.
    let (ix, iy) = match ink {
        Some(b) => (
            f32::from(b.origin.x) + f32::from(b.size.width) * 0.5,
            baseline - (f32::from(b.origin.y) + f32::from(b.size.height) * 0.5),
        ),
        None => (f32::from(shaped.width) * 0.5, size * 0.5),
    };
    let _ = shaped.paint(point(px(cx - ix), px(cy - iy)), px(size), window, app);
}

/// Characters that get an emphasis mark: delegates to shared `typeset::takes_emphasis`.
fn takes_emphasis(c: char) -> bool {
    hanstat_reading_core::typeset::takes_emphasis(c)
}

use hanstat_reading_core::typeset::{RubyRun, place_ruby, ruby_size, split_ruby};

impl ReaderParagraph {
    fn reveal_bytes(mut self, bytes: Option<usize>) -> Self {
        self.reveal_bytes = bytes;
        self
    }

    /// Ruby bases of more than one character and `sup`/`sub` spans bound to their base:
    /// kept on one line (JLREQ §3.3.6, KLREQ §7.1.4 #6).
    fn ruby_keep(&self) -> Vec<std::ops::Range<usize>> {
        let mut out: Vec<std::ops::Range<usize>> = self
            .ruby
            .iter()
            .filter(|r| {
                self.text
                    .get(r.bytes.clone())
                    .is_some_and(|b| b.chars().nth(1).is_some())
            })
            .map(|r| r.bytes.clone())
            .collect();
        for sp in self.css_spans.iter().filter(|s| s.valign != 0) {
            if sp.bytes.start > 0
                && sp.bytes.end <= self.text.len()
                && let Some((prev_start, _)) =
                    self.text[..sp.bytes.start].char_indices().next_back()
            {
                out.push(prev_start..sp.bytes.end);
            }
        }
        out
    }

    /// `bounds` less the book's inline margins and vertical padding.
    fn inner(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let w = (bounds.size.width - px(self.margin_start + self.margin_end)).max(px(80.0));
        let h = (bounds.size.height - px(self.pad_top + self.pad_bottom)).max(px(1.0));
        Bounds::new(
            point(
                bounds.origin.x + px(self.margin_start),
                bounds.origin.y + px(self.pad_top),
            ),
            size(w, h),
        )
    }
}

struct ParagraphPrepaint {
    typeset: Arc<TypesetParagraph>,
    hitbox: Hitbox,
}

impl IntoElement for ReaderParagraph {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for ReaderParagraph {
    type RequestLayoutState = ();
    type PrepaintState = ParagraphPrepaint;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::NamedInteger(
            SharedString::from("reader-para-el"),
            self.para_idx as u64,
        ))
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let text = self.text.clone();
        let font_family = self.font_family.clone();
        let font_weight = self.font_weight;
        let font_size = self.font_size;
        let line_height = self.line_height;
        let indent = self.first_line_indent;
        let opts = self.typo_opts;
        let margins = self.margin_start + self.margin_end;
        let pad_v = self.pad_top + self.pad_bottom;
        let keep = self.ruby_keep();
        let css_spans_for_layout = self.css_spans.clone();

        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();

        let layout_id =
            window.request_measured_layout(style, move |known, available, window, cx| {
                let wrap_w = match known.width {
                    Some(w) => w,
                    None => match available.width {
                        AvailableSpace::Definite(w) => w,
                        AvailableSpace::MinContent => px(120.0),
                        AvailableSpace::MaxContent => px(640.0),
                    },
                }
                .max(px(80.0));
                let outer_w = wrap_w;
                let wrap_w = (wrap_w - px(margins)).max(px(80.0));

                let mut f = font(font_family.clone());
                f.weight = font_weight;
                f.fallbacks = Some(typo_fallbacks(opts));
                let ts = typeset_paragraph_cached_styled(
                    &text,
                    &font_family,
                    f,
                    font_size,
                    line_height,
                    f32::from(wrap_w),
                    indent,
                    opts,
                    &keep,
                    &css_spans_for_layout,
                    window,
                    cx,
                );
                size(outer_w, ts.height().max(line_height) + px(pad_v))
            });

        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let wrap_w = f32::from(self.inner(bounds).size.width);
        let mut f = font(self.font_family.clone());
        f.weight = self.font_weight;
        f.fallbacks = Some(typo_fallbacks(self.typo_opts));
        let typeset = typeset_paragraph_cached_styled(
            &self.text,
            &self.font_family,
            f,
            self.font_size,
            self.line_height,
            wrap_w,
            self.first_line_indent,
            self.typo_opts,
            &self.ruby_keep(),
            &self.css_spans,
            window,
            cx,
        );
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        ParagraphPrepaint { typeset, hitbox }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let reveal_bytes = self.reveal_bytes;
        if reveal_bytes == Some(0) {
            return;
        }
        let clip_range = |r: &Range<usize>| -> Option<Range<usize>> {
            let end = reveal_bytes.map_or(r.end, |lim| r.end.min(lim));
            (r.start < end).then_some(r.start..end)
        };

        let outer_bounds = bounds;
        if let Some(bg) = self.block_bg {
            let box_bounds = Bounds::new(
                point(bounds.origin.x - px(4.0), bounds.origin.y - px(2.0)),
                size(bounds.size.width + px(8.0), bounds.size.height + px(4.0)),
            );
            let mut quad = fill(box_bounds, bg).corner_radii(px(self.block_radius.max(3.0)));
            if let Some((bc, bw)) = self.block_border {
                quad = quad
                    .border_color(bc)
                    .border_widths(gpui::Edges::all(px(bw)));
            }
            window.paint_quad(quad);
        } else if let Some((bc, bw)) = self.block_border {
            let box_bounds = Bounds::new(
                point(bounds.origin.x - px(4.0), bounds.origin.y - px(2.0)),
                size(bounds.size.width + px(8.0), bounds.size.height + px(4.0)),
            );
            let quad = fill(box_bounds, gpui::transparent_black())
                .corner_radii(px(self.block_radius.max(2.0)))
                .border_color(bc)
                .border_widths(gpui::Edges::all(px(bw)));
            window.paint_quad(quad);
        }
        // Per-side EPUB CSS borders (top, right, bottom, left) & blockquote accent bar.
        if self.quote {
            let bar_x = outer_bounds.origin.x + px((self.margin_start - 10.0).max(0.0));
            window.paint_quad(
                fill(
                    Bounds::new(
                        point(bar_x, outer_bounds.origin.y + px(2.0)),
                        size(px(3.0), (outer_bounds.size.height - px(4.0)).max(px(8.0))),
                    ),
                    with_alpha(self.accent_color, 0.55),
                )
                .corner_radii(px(1.5)),
            );
        }
        if self.list_item && self.byte_offset == 0 {
            let dot_x = outer_bounds.origin.x + px((self.margin_start - 12.0).max(2.0));
            let dot_y = outer_bounds.origin.y + self.line_height * 0.5 - px(2.5);
            window.paint_quad(
                fill(
                    Bounds::new(point(dot_x, dot_y), size(px(5.0), px(5.0))),
                    self.secondary_ink,
                )
                .corner_radii(px(2.5)),
            );
        }
        if self.side_borders.iter().any(|&b| b) && self.block_border.is_none() {
            let bc = with_alpha(self.border_color, 0.85);
            if self.side_borders[0] {
                window.paint_quad(fill(
                    Bounds::new(outer_bounds.origin, size(outer_bounds.size.width, px(1.0))),
                    bc,
                ));
            }
            if self.side_borders[2] {
                window.paint_quad(fill(
                    Bounds::new(
                        point(outer_bounds.origin.x, outer_bounds.bottom() - px(1.0)),
                        size(outer_bounds.size.width, px(1.0)),
                    ),
                    bc,
                ));
            }
            if self.side_borders[3] && !self.quote {
                window.paint_quad(fill(
                    Bounds::new(outer_bounds.origin, size(px(2.0), outer_bounds.size.height)),
                    bc,
                ));
            }
            if self.side_borders[1] {
                window.paint_quad(fill(
                    Bounds::new(
                        point(outer_bounds.right() - px(2.0), outer_bounds.origin.y),
                        size(px(2.0), outer_bounds.size.height),
                    ),
                    bc,
                ));
            }
        }
        if let Some(bg) = self.tts_bg {
            window.paint_quad(fill(bounds, bg).corner_radii(px(6.0)));
        }
        // The text sits inside the book's margins.
        let bounds = self.inner(bounds);

        let typeset = prepaint.typeset.clone();

        // Inline saved passage highlights (soft warm tint; clickable to view/edit private note)
        for (_, sr) in &self.saved_ranges {
            let Some(vis) = clip_range(sr) else {
                continue;
            };
            for rect in typeset.highlight_rects(bounds, &vis) {
                window.paint_quad(fill(rect, self.saved_bg).corner_radii(px(3.0)));
            }
        }

        // Word-status highlights (background tint or crisp rounded underline)
        for mark in self.word_marks.iter() {
            if self.highlight_by_anki
                && !crate::reader_state::highlight_status_visible(
                    mark.status,
                    self.highlight_statuses,
                )
            {
                continue;
            }
            let Some(vis) = clip_range(&mark.byte_range) else {
                continue;
            };
            let base_col = match mark.status {
                Status::NotInAnki => self.word_colors[0],
                Status::New => self.word_colors[1],
                Status::Learning => self.word_colors[2],
                Status::Young => self.word_colors[3],
                Status::Mature | Status::Listed => self.word_colors[4],
            };
            if self.highlight_underline {
                let alpha = match mark.status {
                    Status::NotInAnki | Status::Learning => 0.88,
                    Status::New => 0.85,
                    Status::Young => 0.78,
                    Status::Mature | Status::Listed => 0.65,
                };
                let col = with_alpha(base_col, alpha);
                for rect in typeset.highlight_rects(bounds, &vis) {
                    let ul = Bounds::new(
                        point(rect.origin.x + px(1.0), rect.bottom() - px(1.5)),
                        size((rect.size.width - px(2.0)).max(px(4.0)), px(2.0)),
                    );
                    window.paint_quad(fill(ul, col).corner_radii(px(1.0)));
                }
            } else {
                let col = with_alpha(base_col, if self.dark_theme { 0.24 } else { 0.20 });
                for rect in typeset.highlight_rects(bounds, &vis) {
                    window.paint_quad(fill(rect, col).corner_radii(px(3.0)));
                }
            }
        }

        // Active TTS sentence highlight
        if let Some(sr) = self.tts_sent_range.as_ref().and_then(clip_range) {
            for rect in typeset.highlight_rects(bounds, &sr) {
                window.paint_quad(fill(rect, self.tts_sent_bg).corner_radii(px(4.0)));
            }
        }

        // In-book search highlights (passive matches + distinct active hit)
        for range in &self.search_ranges {
            if self.search_active_range.as_ref() == Some(range) {
                continue;
            }
            let Some(vis) = clip_range(range) else {
                continue;
            };
            for rect in typeset.highlight_rects(bounds, &vis) {
                window.paint_quad(fill(rect, self.search_bg).corner_radii(px(3.0)));
            }
        }
        if let Some(active) = self.search_active_range.as_ref().and_then(clip_range) {
            for rect in typeset.highlight_rects(bounds, &active) {
                let clip = window.content_mask().bounds;
                self.search_rects.borrow_mut().push((rect, clip));
                window.paint_quad(fill(rect, self.search_active_bg).corner_radii(px(4.0)));
                let ul = Bounds::new(
                    point(rect.origin.x + px(1.0), rect.bottom() - px(2.0)),
                    size((rect.size.width - px(2.0)).max(px(4.0)), px(2.0)),
                );
                window.paint_quad(fill(ul, self.search_active_border).corner_radii(px(1.0)));
            }
        }

        // Drag-selected text highlight
        if let Some(sel) = self.selection_range.as_ref().and_then(clip_range) {
            for rect in typeset.highlight_rects(bounds, &sel) {
                window.paint_quad(fill(rect, self.selection_bg).corner_radii(px(3.0)));
            }
        }

        // Looked-up word highlight (ONLY the exact matched word!)
        for range in &self.highlights {
            let Some(vis) = clip_range(range) else {
                continue;
            };
            for rect in typeset.highlight_rects(bounds, &vis) {
                window.paint_quad(fill(rect, self.highlight_bg).corner_radii(px(4.0)));
            }
        }

        typeset.paint_styled_prefix(
            bounds.origin,
            self.ink,
            &self.css_spans,
            reveal_bytes,
            window,
        );

        // Ruby: drawn in the space above each line's em box; the text's own
        // layout is untouched. Place all runs on the line so settled positions never shift,
        // then paint only runs whose base has been revealed.
        let fs = f32::from(self.font_size);
        let lh = f32::from(self.line_height);
        if !self.ruby.is_empty()
            && let Some(rs) = ruby_size(fs, lh - fs)
        {
            let v_pad = ((lh - fs) * 0.32).max(1.0);
            let mut f = font(self.font_family.clone());
            f.fallbacks = Some(typo_fallbacks(self.typo_opts));
            let ink = with_alpha(self.ink, 0.9);
            let gen_ink = with_alpha(self.secondary_ink, 0.9);
            let shape = |t: String, generated: bool, window: &mut Window| {
                let run = gpui::TextRun {
                    len: t.len(),
                    font: f.clone(),
                    color: if generated { gen_ink } else { ink },
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                window
                    .text_system()
                    .shape_line(SharedString::from(t), px(rs), &[run], None)
            };
            // Per line: (line top, base runs, their reading characters, whether revealed).
            type RubyLine = (f32, Vec<RubyRun>, Vec<Vec<gpui::ShapedLine>>, Vec<bool>);
            let mut lines: Vec<RubyLine> = Vec::new();
            for span in &self.ruby {
                let span_revealed = reveal_bytes.is_none_or(|lim| span.bytes.end <= lim);
                let rects = typeset.highlight_rects(bounds, &span.bytes);
                let widths: Vec<f32> = rects.iter().map(|b| f32::from(b.size.width)).collect();
                for (rect, part) in rects.iter().zip(split_ruby(&span.text, &widths)) {
                    if part.is_empty() {
                        continue;
                    }
                    let top = f32::from(rect.origin.y) - v_pad;
                    let glyphs: Vec<gpui::ShapedLine> = part
                        .chars()
                        .map(|c| shape(c.to_string(), span.generated, window))
                        .collect();
                    let adv: Vec<f32> = glyphs.iter().map(|g| f32::from(g.width)).collect();
                    let b0 = f32::from(rect.origin.x);
                    let b1 = f32::from(rect.origin.x + rect.size.width);
                    let mut run = if hanstat_reading_core::typeset::is_pinyin_reading(&part) {
                        RubyRun::pinyin(b0, b1, adv)
                    } else {
                        RubyRun::kana(b0, b1, adv)
                    };
                    // JLREQ §3.3.8: limit ruby overhang against adjacent kanji vs kana.
                    if let Some(prev_ch) = self.text[..span.bytes.start].chars().next_back() {
                        run.max_overhang_l = if hanstat_reading_core::chars::is_han(prev_ch) {
                            0.0
                        } else {
                            rs
                        };
                    }
                    if let Some(next_ch) = self.text[span.bytes.end..].chars().next() {
                        run.max_overhang_r = if hanstat_reading_core::chars::is_han(next_ch) {
                            0.0
                        } else {
                            rs
                        };
                    }
                    match lines.iter_mut().find(|l| (l.0 - top).abs() < 0.5) {
                        Some(l) => {
                            l.1.push(run);
                            l.2.push(glyphs);
                            l.3.push(span_revealed);
                        }
                        None => lines.push((top, vec![run], vec![glyphs], vec![span_revealed])),
                    }
                }
            }
            for (top, mut runs, mut glyphs, revealed_flags) in lines {
                let mut order: Vec<usize> = (0..runs.len()).collect();
                order.sort_by(|&a, &b| runs[a].b0.total_cmp(&runs[b].b0));
                let sorted_runs: Vec<RubyRun> = order
                    .iter()
                    .map(|&k| RubyRun {
                        b0: runs[k].b0,
                        b1: runs[k].b1,
                        advances: std::mem::take(&mut runs[k].advances),
                        solid: runs[k].solid,
                        max_overhang_l: runs[k].max_overhang_l,
                        max_overhang_r: runs[k].max_overhang_r,
                    })
                    .collect();
                let placed = place_ruby(
                    &sorted_runs,
                    f32::from(bounds.origin.x),
                    f32::from(bounds.right()),
                );
                let em_top = top + (lh - fs) * 0.5;
                let y = em_top - rs - 1.0;
                for (pos, &k) in placed.iter().zip(&order) {
                    if !revealed_flags[k] {
                        continue;
                    }
                    for (x, g) in pos.iter().zip(std::mem::take(&mut glyphs[k])) {
                        let _ = g.paint(point(px(*x), px(y)), px(rs), window, cx);
                    }
                }
            }
        }

        // Emphasis marks (傍点): a mark centred over (or under) each character,
        // in the space between lines; the text does not move.
        if !self.emphasis.is_empty()
            && let Some(ms) = ruby_size(fs, lh - fs)
        {
            let mut f = font(self.font_family.clone());
            f.fallbacks = Some(typo_fallbacks(self.typo_opts));
            let default_ink = with_alpha(self.ink, 0.9);
            let half_lead = (lh - fs) * 0.5;
            for span in &self.emphasis {
                let default_under = span.under.unwrap_or(self.emphasis_under);
                let mark = span.mark.mark_for(false, self.emphasis_under).to_owned();
                if mark.is_empty() {
                    continue;
                }
                let ink = span
                    .color
                    .map(|c| with_alpha(book_text_hsla(c, self.page_rgb, self.dark_theme), 0.9))
                    .unwrap_or(default_ink);
                let run = gpui::TextRun {
                    len: mark.len(),
                    font: f.clone(),
                    color: ink,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    SharedString::from(mark.clone()),
                    px(ms),
                    &[run],
                    None,
                );
                for (row, line) in typeset.lines.iter().enumerate() {
                    let line_top = f32::from(bounds.origin.y) + row as f32 * lh;
                    for atom in &line.atoms {
                        let b = atom.byte_range.start;
                        if reveal_bytes.is_some_and(|lim| b >= lim) {
                            continue;
                        }
                        if b < span.bytes.start || b >= span.bytes.end {
                            continue;
                        }
                        if !self.text[b..].chars().next().is_some_and(takes_emphasis) {
                            continue;
                        }
                        // Prevent ruby + emphasis overlap (JLREQ §3.3.9): if ruby already sits
                        // above this character, move the emphasis mark below it.
                        let has_ruby = self
                            .ruby
                            .iter()
                            .any(|r| b >= r.bytes.start && b < r.bytes.end);
                        let under = default_under || has_ruby;
                        let y = if under {
                            line_top + half_lead + fs + 1.0 + ms * 0.5
                        } else {
                            line_top + half_lead - 1.0 - ms * 0.5
                        };
                        let cx_ = f32::from(bounds.origin.x) + atom.hit_x + atom.hit_w * 0.5;
                        paint_mark_centred(&shaped, &mark, ms, cx_, y, window, cx);
                    }
                }
            }
        }

        // Modifier-key hover lookup AND drag-selection extension
        let hitbox = prepaint.hitbox.clone();
        let entity = self.entity.clone();
        let text = self.text.clone();
        let chapter_idx = self.chapter_idx;
        let para_idx = self.para_idx;
        let byte_offset = self.byte_offset;
        let line_height = self.line_height;
        let font_size = self.font_size;
        let modifier = self.modifier;
        let ts_for_move = typeset.clone();
        let has_above_mark = !self.ruby.is_empty()
            || self
                .emphasis
                .iter()
                .any(|s| !s.under.unwrap_or(self.emphasis_under));
        let ruby_above = if has_above_mark && let Some(rs) = ruby_size(fs, lh - fs) {
            let v_pad = ((lh - fs) * 0.32).max(1.0);
            (v_pad - (lh - fs) * 0.5 + rs + 1.0).max(0.0)
        } else {
            0.0
        };

        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase != gpui::DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                return;
            }
            let watch_auto_hide = {
                let app_r = entity.read(cx);
                app_r.dict_engine.config.auto_hide && app_r.active_lookup.is_some()
            };
            if ev.pressed_button != Some(MouseButton::Left)
                && !modifier.is_held(&ev.modifiers)
                && !watch_auto_hide
            {
                return;
            }
            let local = point(
                ev.position.x - bounds.origin.x,
                ev.position.y - bounds.origin.y,
            );
            let Some(byte_idx) = ts_for_move.char_start_at(local) else {
                return;
            };
            if reveal_bytes.is_some_and(|lim| byte_idx >= lim) {
                return;
            }

            if ev.pressed_button == Some(MouseButton::Left) {
                let end_b = text[byte_idx..]
                    .chars()
                    .next()
                    .map(|c| byte_idx + c.len_utf8())
                    .unwrap_or(byte_idx);
                entity.update(cx, |app, cx| {
                    if app.reader_selecting
                        && let Some(sel) = &mut app.reader_selection
                        && sel.chapter_idx == chapter_idx
                        && sel.para_idx == para_idx
                    {
                        sel.focus_byte = end_b;
                        let r = sel.byte_range();
                        if r.end <= text.len()
                            && text.is_char_boundary(r.start)
                            && text.is_char_boundary(r.end)
                        {
                            sel.text = text[r].trim_matches('　').to_owned();
                        }
                        cx.notify();
                    }
                });
                return;
            }

            let mod_held = modifier.is_held(&ev.modifiers);
            entity.update(cx, |app, cx| {
                app.note_pointer_on_text(ev.position);
                if !mod_held {
                    return;
                }
                app.schedule_or_trigger_reader_hover_lookup(
                    chapter_idx,
                    para_idx,
                    byte_offset,
                    byte_idx,
                    &text,
                    Bounds::new(
                        point(ev.position.x, ev.position.y),
                        size(font_size, line_height),
                    ),
                    Some(LookupAnchor::horizontal(
                        Arc::clone(&ts_for_move),
                        bounds,
                        ruby_above,
                    )),
                    cx,
                );
            });
        });

        if reveal_bytes.is_none() {
            self.hover_targets.register_paragraph(
                prepaint.hitbox.clone(),
                bounds,
                chapter_idx,
                para_idx,
                byte_offset,
                self.text.clone(),
                font_size,
                line_height,
                typeset.clone(),
                ruby_above,
            );
        }

        let entity_click = self.entity.clone();
        let hitbox_click = prepaint.hitbox.clone();
        let ts_for_click = typeset;
        let text_for_click = self.text.clone();
        let links_for_click = self.links.clone();
        let saved_for_click = self.saved_ranges.clone();
        let book_id_for_click = self.book_id.clone();
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            if phase != gpui::DispatchPhase::Bubble || !hitbox_click.is_hovered(window) {
                return;
            }
            if ev.button == MouseButton::Right {
                let local = point(
                    ev.position.x - bounds.origin.x,
                    ev.position.y - bounds.origin.y,
                );
                let byte_idx = ts_for_click.char_start_at(local);
                if reveal_bytes.is_some_and(|lim| byte_idx.is_none_or(|b| b >= lim)) {
                    return;
                }
                let (clicked_sentence, sent_ctx) =
                    sentence_and_context_at(&text_for_click, byte_idx);
                let pos = ev.position;
                entity_click.update(cx, |app, cx| {
                    let has_sel = app
                        .reader_selection
                        .as_ref()
                        .is_some_and(|s| !s.text.trim().is_empty());
                    let chosen = if has_sel {
                        app.reader_selection
                            .as_ref()
                            .map(|s| s.text.clone())
                            .unwrap_or_else(|| clicked_sentence.clone())
                    } else {
                        clicked_sentence.clone()
                    };
                    let mut context = if has_sel {
                        let para_trim = text_for_click.trim_matches('　').trim();
                        if para_trim != chosen.trim() && !para_trim.is_empty() {
                            Some(para_trim.to_owned())
                        } else {
                            None
                        }
                    } else {
                        sent_ctx.clone()
                    };
                    if context.is_none() && para_idx > 0 {
                        context = app
                            .store
                            .open_book
                            .as_ref()
                            .and_then(|b| b.chapters.get(chapter_idx))
                            .and_then(|c| c.paragraphs.get(para_idx - 1))
                            .map(|p| {
                                let t = p.trim_matches('　').trim();
                                let cnt = t.chars().count();
                                if cnt > 220 {
                                    t.char_indices()
                                        .nth(cnt - 220)
                                        .map_or(t, |(i, _)| &t[i..])
                                        .to_owned()
                                } else {
                                    t.to_owned()
                                }
                            })
                            .filter(|s| !s.is_empty());
                    }
                    app.reader_context_menu = Some(ReaderContextMenu {
                        position: pos,
                        para_idx,
                        text: chosen,
                        context,
                    });
                    cx.notify();
                });
                return;
            }
            if ev.button == MouseButton::Left
                && reveal_bytes.is_none()
                && !modifier.is_modifier_held(&ev.modifiers)
            {
                let local = point(
                    ev.position.x - bounds.origin.x,
                    ev.position.y - bounds.origin.y,
                );
                let byte_idx = ts_for_click.char_start_at(local);
                if let Some(b) = byte_idx {
                    if let Some(lk) = links_for_click
                        .iter()
                        .find(|l| b >= l.bytes.start && b < l.bytes.end)
                        .cloned()
                    {
                        cx.stop_propagation();
                        entity_click.update(cx, |app, cx| {
                            app.reader_context_menu = None;
                            app.close_all_popups();
                            app.jump_to_epub_link(Some(lk.spine), lk.fragment.as_deref(), None, cx);
                        });
                        return;
                    }
                    if ev.click_count >= 2
                        && let Some((item_id, _)) = saved_for_click
                            .iter()
                            .find(|(_, r)| b >= r.start && b < r.end)
                            .cloned()
                    {
                        let bid = book_id_for_click.clone();
                        cx.stop_propagation();
                        entity_click.update(cx, |app, cx| {
                            app.reader_context_menu = None;
                            app.close_all_popups();
                            app.open_saved_item_note_editor(bid, item_id, false, cx);
                        });
                        return;
                    }
                }
                entity_click.update(cx, |app, cx| {
                    app.reader_context_menu = None;
                    app.close_all_popups();
                    // Click-to-jump while Read Aloud is active (non-VN modes; in VN mode clicking advances)
                    if app.reader_layout != ReaderLayoutMode::VisualNovel
                        && app.tts.is_active()
                        && app.tts.current_para() != Some(para_idx)
                    {
                        app.start_reader_tts_from_para(para_idx, cx);
                        return;
                    }
                    if let Some(b) = byte_idx {
                        app.reader_selecting = true;
                        app.reader_selection = Some(ReaderSelection {
                            chapter_idx,
                            para_idx,
                            anchor_byte: b,
                            focus_byte: b,
                            text: String::new(),
                        });
                    } else {
                        app.reader_selection = None;
                    }
                    cx.notify();
                });
            }
        });
    }
}

fn chapter_audio_badge(
    index: usize,
    audio: &crate::tts_engine::chapters::ChapterAudio,
    color: Hsla,
    dark: bool,
) -> impl IntoElement {
    div()
        .id(("chapter-audio", index))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(4.0))
        .text_size(gpui::rems(11.0 / 16.0))
        .text_color(color)
        .tooltip(tip(audio.detail.clone(), dark))
        .child(icon(Icon::SpeakerHigh, 13.0, true, color))
        .child(
            div()
                .max_w(gpui::rems(6.5))
                .truncate()
                .child(audio.label.clone()),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_contents_drawer(
    app: &YeduApp,
    open: &crate::store::OpenBook,
    active_ch: usize,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let tab = app.reader_contents_tab;
    let book_id = open.id.clone();
    let saved_filter_q = app
        .reader_saved_search_input
        .read(cx)
        .value
        .trim()
        .to_lowercase();
    let saved_search_el = if tab != ContentsTab::Chapters {
        Some(app.reader_saved_search_input.update(cx, |inp, cx| {
            inp.render_with_theme(app_th, window, cx).into_any_element()
        }))
    } else {
        None
    };

    let list: AnyElement = if tab == ContentsTab::Chapters {
        // Virtualized TOC: renders only visible rows even for 3,000-chapter web novels.
        let toc_arc = Arc::clone(&open.toc);
        let audio = app.chapter_audio.clone();
        let dark = app_th.dark;
        let chapters_arc = Arc::clone(&open.chapters);
        let toc_len = toc_arc.len();
        let active_toc_idx = open.active_toc_index(active_ch);
        let ent = cx.entity().clone();
        let accent = rth.accent();
        let text_col = rth.text();
        let muted_col = rth.muted();
        let bar_col = rth.bar();
        let hover_col = with_alpha(rth.muted(), 0.14);
        let cjk_ui_font = (open.lang.is_zh())
            .then(|| app.chinese_ui_font_family())
            .flatten();
        gpui::uniform_list("reader-toc-chapters", toc_len, move |range, _win, _cx| {
            let mut rows = Vec::with_capacity(range.len());
            for i in range {
                let toc_item = &toc_arc[i];
                let target_ch = toc_item.spine;
                let ch_chars = chapters_arc
                    .get(target_ch)
                    .map(|c| c.char_count)
                    .unwrap_or(0);
                let selected = active_toc_idx == Some(i);
                let bg = if selected {
                    with_alpha(accent, 0.16)
                } else {
                    with_alpha(bar_col, 0.0)
                };
                let indent = (toc_item.depth.min(4) as f32) * 14.0;
                let ent_click = ent.clone();
                let font_row = cjk_ui_font.clone();
                let toc_frag = toc_item.fragment.clone();
                rows.push(
                    div().w_full().px(px(10.0)).py(px(2.0)).child(
                        div()
                            .id(("toc-row", i))
                            .w_full()
                            .pl(px(10.0 + indent))
                            .pr(px(10.0))
                            .py(px(8.0))
                            .rounded(px(7.0))
                            .bg(bg)
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(hover_col))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .on_click(move |_, _, cx| {
                                let frag = toc_frag.clone();
                                ent_click.update(cx, |this, cx| {
                                    this.jump_to_toc_item(target_ch, frag.as_deref(), cx);
                                    this.reader_contents_open = false;
                                    cx.notify();
                                });
                            })
                            .child(
                                div()
                                    .when_some(font_row, |d, f| d.font_family(f))
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(gpui::rems(13.0 / 16.0))
                                    .line_height(gpui::rems(19.0 / 16.0))
                                    .font_weight(if selected {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if selected { accent } else { text_col })
                                    .truncate()
                                    .child(toc_item.label.clone()),
                            )
                            .when_some(audio.get(target_ch).and_then(Option::as_ref), |d, a| {
                                d.child(chapter_audio_badge(i, a, accent, dark))
                            })
                            .when(ch_chars > 0, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .text_color(muted_col)
                                        .child(fmt_int(ch_chars as u64)),
                                )
                            }),
                    ),
                );
            }
            rows
        })
        .track_scroll(app.nested_list_scroll("reader-toc"))
        .flex_1()
        .min_h_0()
        .w_full()
        .py(px(8.0))
        .into_any_element()
    } else {
        let mut list_inner = div().w_full().p(px(10.0)).flex().flex_col().gap(px(6.0));
        if let Some(search_el) = saved_search_el {
            list_inner = list_inner.child(div().w_full().pb(px(4.0)).child(search_el));
        }
        let matches_filter = |label: &str, excerpt: &str, note: &str| -> bool {
            saved_filter_q.is_empty()
                || label.to_lowercase().contains(&saved_filter_q)
                || excerpt.to_lowercase().contains(&saved_filter_q)
                || note.to_lowercase().contains(&saved_filter_q)
        };
        match tab {
            ContentsTab::Chapters => unreachable!(),
            ContentsTab::Bookmarks => {
                let items = app
                    .bookmarks
                    .bookmarks
                    .get(&open.id)
                    .cloned()
                    .unwrap_or_default();
                let filtered: Vec<_> = items
                    .into_iter()
                    .filter(|bm| {
                        let lbl = open
                            .chapters
                            .get(bm.chapter)
                            .map(|c| c.label.as_str())
                            .unwrap_or(&bm.chapter_label);
                        matches_filter(lbl, &bm.excerpt, &bm.note)
                    })
                    .collect();
                if filtered.is_empty() {
                    list_inner = list_inner.child(
                        div()
                            .flex_none()
                            .p(px(16.0))
                            .text_size(gpui::rems(12.5 / 16.0))
                            .text_color(rth.muted())
                            .child(if saved_filter_q.is_empty() {
                                "No bookmarks yet. Click the bookmark icon in the reader toolbar to save your place."
                            } else {
                                "No bookmarks match that filter."
                            }),
                    );
                } else {
                    for (i, bm) in filtered.iter().enumerate() {
                        let target = bm.chapter;
                        let bm_start = bm.start;
                        let bm_book_del = open.id.clone();
                        let bm_id_del = bm.id.clone();
                        let bm_book_note = open.id.clone();
                        let bm_id_note = bm.id.clone();
                        let bm_excerpt_anki = bm.excerpt.clone();
                        let bm_note_anki = bm.note.clone();
                        let bm_label = open
                            .chapters
                            .get(target)
                            .map(|c| c.label.clone())
                            .unwrap_or_else(|| bm.chapter_label.clone());
                        let has_note = !bm.note.trim().is_empty();
                        let act_hover = with_alpha(rth.muted(), 0.22);
                        list_inner = list_inner.child(
                            div()
                                .id(("bm-row", i))
                                .flex_none()
                                .w_full()
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(with_alpha(rth.page(), 0.55))
                                .border_1()
                                .border_color(rth.border())
                                .cursor(CursorStyle::PointingHand)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.jump_to_saved_item(target, bm_start, true, cx);
                                    this.reader_contents_open = false;
                                    cx.notify();
                                }))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(gpui::rems(12.5 / 16.0))
                                                .line_height(gpui::rems(18.0 / 16.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rth.accent())
                                                .truncate()
                                                .child(bm_label),
                                        )
                                        .child(
                                            div()
                                                .id(("bm-note", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip(
                                                    if has_note {
                                                        "Edit private note"
                                                    } else {
                                                        "Add private note"
                                                    },
                                                    app_th.dark,
                                                ))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open_saved_item_note_editor(
                                                        bm_book_note.clone(),
                                                        bm_id_note.clone(),
                                                        true,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(
                                                    Icon::Pencil,
                                                    12.0,
                                                    has_note,
                                                    if has_note {
                                                        rth.accent()
                                                    } else {
                                                        rth.muted()
                                                    },
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id(("bm-anki", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip("Create Anki card", app_th.dark))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.create_anki_card_from_text(
                                                        bm_excerpt_anki.clone(),
                                                        None,
                                                        bm_note_anki.clone(),
                                                        Some(target),
                                                        None,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(Icon::Cards, 12.0, false, rth.muted())),
                                        )
                                        .child(
                                            div()
                                                .id(("bm-del", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip("Remove bookmark", app_th.dark))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.request_delete_saved_item(
                                                        bm_book_del.clone(),
                                                        bm_id_del.clone(),
                                                        true,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(Icon::Trash, 12.5, false, rth.muted())),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .line_height(gpui::rems(17.0 / 16.0))
                                        .text_color(rth.subtle())
                                        .truncate()
                                        .child(bm.excerpt.clone()),
                                )
                                .when(has_note, |d| {
                                    d.child(
                                        div()
                                            .w_full()
                                            .px(px(7.0))
                                            .py(px(4.0))
                                            .rounded(px(5.0))
                                            .bg(with_alpha(rth.accent(), 0.10))
                                            .text_size(gpui::rems(11.5 / 16.0))
                                            .line_height(gpui::rems(1.0))
                                            .text_color(rth.text())
                                            .child(bm.note.clone()),
                                    )
                                }),
                        );
                    }
                }
            }
            ContentsTab::Passages => {
                let items = app
                    .bookmarks
                    .passages
                    .get(&open.id)
                    .cloned()
                    .unwrap_or_default();
                let filtered: Vec<_> = items
                    .into_iter()
                    .filter(|ps| {
                        let lbl = open
                            .chapters
                            .get(ps.chapter)
                            .map(|c| c.label.as_str())
                            .unwrap_or(&ps.chapter_label);
                        matches_filter(lbl, &ps.excerpt, &ps.note)
                    })
                    .collect();
                if filtered.is_empty() {
                    list_inner = list_inner.child(
                        div()
                            .flex_none()
                            .p(px(16.0))
                            .text_size(gpui::rems(12.5 / 16.0))
                            .text_color(rth.muted())
                            .child(if saved_filter_q.is_empty() {
                                "No saved passages yet. Right-click a passage in the Reader and choose Save passage."
                            } else {
                                "No passages match that filter."
                            }),
                    );
                } else {
                    for (i, ps) in filtered.iter().enumerate() {
                        let target = ps.chapter;
                        let ps_start = ps.start;
                        let ps_label = open
                            .chapters
                            .get(target)
                            .map(|c| c.label.clone())
                            .unwrap_or_else(|| ps.chapter_label.clone());
                        let bid_del = book_id.clone();
                        let pid_del = ps.id.clone();
                        let bid_note = book_id.clone();
                        let pid_note = ps.id.clone();
                        let ps_excerpt_anki = ps.excerpt.clone();
                        let ps_note_anki = ps.note.clone();
                        let has_note = !ps.note.trim().is_empty();
                        let act_hover = with_alpha(rth.muted(), 0.22);
                        list_inner = list_inner.child(
                            div()
                                .id(("ps-row", i))
                                .flex_none()
                                .w_full()
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(with_alpha(rth.page(), 0.55))
                                .border_1()
                                .border_color(rth.border())
                                .flex()
                                .flex_col()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .id(("ps-jump", i))
                                                .flex_1()
                                                .min_w_0()
                                                .cursor(CursorStyle::PointingHand)
                                                .text_size(gpui::rems(11.5 / 16.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rth.accent())
                                                .truncate()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.jump_to_saved_item(
                                                        target, ps_start, true, cx,
                                                    );
                                                    this.reader_contents_open = false;
                                                    cx.notify();
                                                }))
                                                .child(ps_label),
                                        )
                                        .child(
                                            div()
                                                .id(("ps-note", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip(
                                                    if has_note {
                                                        "Edit private note"
                                                    } else {
                                                        "Add private note"
                                                    },
                                                    app_th.dark,
                                                ))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open_saved_item_note_editor(
                                                        bid_note.clone(),
                                                        pid_note.clone(),
                                                        false,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(
                                                    Icon::Pencil,
                                                    12.0,
                                                    has_note,
                                                    if has_note {
                                                        rth.accent()
                                                    } else {
                                                        rth.muted()
                                                    },
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id(("ps-anki", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip("Create Anki card", app_th.dark))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.create_anki_card_from_text(
                                                        ps_excerpt_anki.clone(),
                                                        None,
                                                        ps_note_anki.clone(),
                                                        Some(target),
                                                        None,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(Icon::Cards, 12.0, false, rth.muted())),
                                        )
                                        .child(
                                            div()
                                                .id(("ps-del", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip("Remove passage", app_th.dark))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.request_delete_saved_item(
                                                        bid_del.clone(),
                                                        pid_del.clone(),
                                                        false,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(Icon::Trash, 12.5, false, rth.muted())),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.5 / 16.0))
                                        .line_height(gpui::rems(18.0 / 16.0))
                                        .text_color(rth.text())
                                        .child(ps.excerpt.clone()),
                                )
                                .when(has_note, |d| {
                                    d.child(
                                        div()
                                            .w_full()
                                            .px(px(7.0))
                                            .py(px(4.0))
                                            .rounded(px(5.0))
                                            .bg(with_alpha(rth.accent(), 0.10))
                                            .text_size(gpui::rems(11.5 / 16.0))
                                            .line_height(gpui::rems(1.0))
                                            .text_color(rth.text())
                                            .child(ps.note.clone()),
                                    )
                                }),
                        );
                    }
                }
            }
        }
        div()
            .id("reader-toc-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(list_inner)
            .into_any_element()
    };

    div()
        .id("reader-drawer")
        .occlude()
        .absolute()
        .top(app_th.sz(44.0))
        .bottom(app_th.sz(32.0))
        .right_0()
        .w(app_th.sz(340.0))
        .max_w_full()
        .bg(rth.bar())
        .border_l_1()
        .border_color(rth.border())
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex_none()
                .px(px(14.0))
                .py(px(12.0))
                .border_b_1()
                .border_color(rth.border())
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(13.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.text())
                                .child("Contents"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .when(tab == ContentsTab::Chapters, |d| {
                                    let copy_hover = with_alpha(rth.muted(), 0.16);
                                    d.child(
                                        div()
                                            .id("drawer-copy-toc")
                                            .h(app_th.sz(24.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(rth.desk())
                                            .border_1()
                                            .border_color(rth.border())
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor(CursorStyle::PointingHand)
                                            .hover(move |s| s.bg(copy_hover))
                                            .text_size(gpui::rems(11.5 / 16.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rth.text())
                                            .tooltip(tip(
                                                "Copy table of contents with character counts",
                                                app_th.dark,
                                            ))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.copy_reader_toc(cx);
                                            }))
                                            .child(icon(Icon::Copy, 12.0, false, rth.subtle()))
                                            .child("Copy"),
                                    )
                                })
                                .child(
                                    div()
                                        .id("drawer-close")
                                        .cursor(CursorStyle::PointingHand)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reader_contents_open = false;
                                            cx.notify();
                                        }))
                                        .child(icon(Icon::X, 15.0, false, rth.subtle())),
                                ),
                        ),
                )
                .child(
                    segmented_track(app_th)
                        .child(
                            segmented_item(
                                "ct-ch",
                                "Chapters",
                                tab == ContentsTab::Chapters,
                                app_th,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.reader_contents_tab != ContentsTab::Chapters {
                                    this.reader_contents_tab = ContentsTab::Chapters;
                                    this.scroll_toc_to_current();
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "ct-bm",
                                "Bookmarks",
                                tab == ContentsTab::Bookmarks,
                                app_th,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_contents_tab = ContentsTab::Bookmarks;
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "ct-ps",
                                "Passages",
                                tab == ContentsTab::Passages,
                                app_th,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_contents_tab = ContentsTab::Passages;
                                cx.notify();
                            })),
                        ),
                ),
        )
        .child(list)
        .with_animation(
            ("drawer-slide", app.reader_contents_open as usize),
            motion::editorial(reduce),
            move |el, t| {
                let dx = if reduce { 0.0 } else { (1.0 - t) * 24.0 };
                el.opacity(t).mr(px(-dx))
            },
        )
}

/// The width of the search panel at the side of the page.
const SEARCH_DRAWER_W: f32 = 380.0;

fn render_search_drawer(
    app: &YeduApp,
    open: &crate::store::OpenBook,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> AnyElement {
    let input_el = app.reader_search_input.update(cx, |inp, cx| {
        inp.render_with_theme(app_th, window, cx).into_any_element()
    });
    let hits_arc = Arc::clone(&app.reader_search_hits);
    let hit_count = hits_arc.len();
    let active_hit = app.reader_search_active_hit;
    let has_query = !app.reader_search_norm_query.is_empty();
    let searching = app.reader_search_searching;
    let drawer_w = f32::from(app_th.sz(SEARCH_DRAWER_W));
    let panel = app.reader_search_panel;

    let count_label = if searching {
        "Searching…".to_owned()
    } else if !has_query {
        String::new()
    } else if hit_count == 0 {
        "No matches".to_owned()
    } else if let Some(cur) = active_hit.filter(|&i| i < hit_count) {
        format!(
            "{} / {}",
            fmt_int((cur + 1) as u64),
            fmt_int(hit_count as u64)
        )
    } else if hit_count == 1 {
        "1 match".to_owned()
    } else {
        format!("{} matches", fmt_int(hit_count as u64))
    };

    let nav_hover = with_alpha(rth.muted(), 0.16);
    let nav_btn = |id: &'static str, ic: Icon, tip_text: &'static str, delta: isize| {
        div()
            .id(id)
            .w(app_th.sz(26.0))
            .h(app_th.sz(26.0))
            .rounded(px(6.0))
            .bg(rth.desk())
            .border_1()
            .border_color(rth.border())
            .flex()
            .items_center()
            .justify_center()
            .when(hit_count > 0, |d| {
                d.cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(nav_hover))
                    .tooltip(tip(tip_text, app_th.dark))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.step_reader_search_hit(delta, cx);
                    }))
            })
            .when(hit_count == 0, |d| d.opacity(0.35))
            .child(icon(ic, 12.5, false, rth.subtle()))
    };

    let prev_btn = nav_btn(
        "search-hit-prev",
        Icon::CaretUp,
        "Previous match (Shift+Enter)",
        -1,
    );
    let next_btn = nav_btn("search-hit-next", Icon::CaretDown, "Next match (Enter)", 1);
    let close_btn = div()
        .id("search-pop-close")
        .flex_none()
        .w(app_th.sz(26.0))
        .h(app_th.sz(26.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(nav_hover))
        .on_click(cx.listener(|this, _, window, cx| {
            this.reader_search_open = false;
            this.focus_handle.focus(window);
            cx.notify();
        }))
        .child(icon(Icon::X, 15.0, false, rth.subtle()));
    let count_pill = (!count_label.is_empty()).then(|| {
        div()
            .flex_none()
            .px(px(7.0))
            .py(px(2.0))
            .rounded_full()
            .bg(with_alpha(rth.accent(), 0.14))
            .text_size(gpui::rems(11.0 / 16.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rth.accent())
            .child(count_label)
    });

    if panel.is_bar() {
        // Above the Read aloud controls, which sit at the bottom.
        let bottom = if app.tts.is_active() { 82.0 } else { 40.0 };
        return div()
            .id("reader-search-bar")
            .absolute()
            .left_0()
            .right_0()
            .map(|d| match panel {
                SearchPanel::BarTop => d.top(app_th.sz(52.0)),
                _ => d.bottom(app_th.sz(bottom)),
            })
            .px(px(12.0))
            .flex()
            .justify_center()
            .child(
                div()
                    .id("reader-search-bar-box")
                    .occlude()
                    .w_full()
                    .max_w(app_th.sz(520.0))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(10.0))
                    .bg(rth.bar())
                    .border_1()
                    .border_color(rth.border())
                    .shadow(vec![gpui::BoxShadow {
                        color: gpui::hsla(0.0, 0.0, 0.0, if rth.dark { 0.42 } else { 0.16 }),
                        offset: gpui::point(px(0.0), px(4.0)),
                        blur_radius: px(20.0),
                        spread_radius: px(0.0),
                    }])
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .child(div().flex_1().min_w_0().child(input_el))
                    .children(count_pill)
                    .child(prev_btn)
                    .child(next_btn)
                    .child(
                        div()
                            .id("search-show-results")
                            .flex_none()
                            .w(app_th.sz(26.0))
                            .h(app_th.sz(26.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(nav_hover))
                            .tooltip(tip("Show all results", app_th.dark))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_search_panel = SearchPanel::Right;
                                cx.notify();
                            }))
                            .child(icon(Icon::List, 15.0, false, rth.subtle())),
                    )
                    .child(close_btn),
            )
            .with_animation(
                ("search-bar-fade", panel as usize),
                motion::editorial(reduce),
                |el, t| el.opacity(t),
            )
            .into_any_element();
    }
    let on_left = panel == SearchPanel::Left;

    let cjk_ui_font = (open.lang.is_zh())
        .then(|| app.chinese_ui_font_family())
        .flatten();

    let body: AnyElement = if hit_count > 0 {
        let ent = cx.entity().clone();
        let accent = rth.accent();
        let text_col = rth.text();
        let muted_col = rth.muted();
        let page_col = rth.page();
        let border_col = rth.border();
        let hover_bg = with_alpha(accent, 0.14);
        let active_bg = with_alpha(accent, if rth.dark { 0.20 } else { 0.15 });
        let active_border = with_alpha(accent, 0.55);
        let idle_bg = with_alpha(page_col, 0.58);
        let idle_border = with_alpha(border_col, 0.55);
        let match_hl_bg = with_alpha(hex(rth.orange), if rth.dark { 0.36 } else { 0.34 });
        let font_opt = cjk_ui_font.clone();

        gpui::uniform_list(
            "reader-search-results",
            hit_count,
            move |range, _win, _cx| {
                let mut rows = Vec::with_capacity(range.len());
                for i in range {
                    let hit = &hits_arc[i];
                    let is_active = active_hit == Some(i);
                    let ent_click = ent.clone();
                    let font_row = font_opt.clone();
                    let snippet_text =
                        if hit.snippet_match_range.start < hit.snippet_match_range.end
                            && hit.snippet_match_range.end <= hit.snippet.len()
                            && hit.snippet.is_char_boundary(hit.snippet_match_range.start)
                            && hit.snippet.is_char_boundary(hit.snippet_match_range.end)
                        {
                            StyledText::new(SharedString::from(hit.snippet.clone()))
                                .with_highlights(vec![(
                                    hit.snippet_match_range.clone(),
                                    HighlightStyle {
                                        background_color: Some(match_hl_bg),
                                        color: Some(text_col),
                                        font_weight: Some(FontWeight::SEMIBOLD),
                                        ..Default::default()
                                    },
                                )])
                        } else {
                            StyledText::new(SharedString::from(hit.snippet.clone()))
                        };

                    rows.push(
                        div().w_full().h(px(76.0)).px(px(10.0)).py(px(3.0)).child(
                            div()
                                .id(("srch-hit", i))
                                .size_full()
                                .px(px(10.0))
                                .py(px(8.0))
                                .rounded(px(8.0))
                                .overflow_hidden()
                                .bg(if is_active { active_bg } else { idle_bg })
                                .border_1()
                                .border_color(if is_active {
                                    active_border
                                } else {
                                    idle_border
                                })
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.bg(hover_bg))
                                .on_click(move |_, _, cx| {
                                    ent_click.update(cx, |this, cx| {
                                        this.jump_to_search_hit(i, cx);
                                    });
                                })
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .when_some(font_row.clone(), |d, f| {
                                                    d.font_family(f)
                                                })
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(gpui::rems(11.0 / 16.0))
                                                .line_height(gpui::rems(14.0 / 16.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(accent)
                                                .truncate()
                                                .child(hit.chapter_label.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(gpui::rems(10.5 / 16.0))
                                                .line_height(gpui::rems(14.0 / 16.0))
                                                .text_color(if is_active {
                                                    accent
                                                } else {
                                                    muted_col
                                                })
                                                .child(format!("#{}", fmt_int((i + 1) as u64))),
                                        ),
                                )
                                .child(
                                    div()
                                        .when_some(font_row, |d, f| d.font_family(f))
                                        .w_full()
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_hidden()
                                        .text_size(gpui::rems(12.5 / 16.0))
                                        .line_height(gpui::rems(18.0 / 16.0))
                                        .text_color(text_col)
                                        .child(snippet_text),
                                ),
                        ),
                    );
                }
                rows
            },
        )
        .track_scroll(app.reader_search_scroll.clone())
        .flex_1()
        .min_h_0()
        .w_full()
        .py(px(8.0))
        .into_any_element()
    } else {
        let msg = if searching {
            "Searching book…"
        } else if has_query {
            "No matches found in this book."
        } else if open.lang.is_zh() {
            "Search across every chapter in this book. Simplified and Traditional characters match automatically."
        } else {
            "Search across every chapter in this book."
        };
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(20.0))
            .py(px(28.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.0))
            .child(icon(Icon::MagnifyingGlass, 22.0, false, rth.muted()))
            .child(
                div()
                    .text_center()
                    .text_size(gpui::rems(12.5 / 16.0))
                    .line_height(gpui::rems(19.0 / 16.0))
                    .text_color(rth.muted())
                    .child(msg),
            )
            .into_any_element()
    };

    div()
        .id("reader-search-drawer")
        .occlude()
        .absolute()
        .top(app_th.sz(44.0))
        .bottom(app_th.sz(32.0))
        .map(|d| if on_left { d.left_0() } else { d.right_0() })
        .w(px(drawer_w))
        .max_w_full()
        .bg(rth.bar())
        .map(|d| {
            if on_left {
                d.border_r_1()
            } else {
                d.border_l_1()
            }
        })
        .border_color(rth.border())
        .shadow(vec![gpui::BoxShadow {
            color: gpui::hsla(0.0, 0.0, 0.0, if rth.dark { 0.42 } else { 0.14 }),
            offset: gpui::point(px(if on_left { 6.0 } else { -6.0 }), px(0.0)),
            blur_radius: px(24.0),
            spread_radius: px(0.0),
        }])
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex_none()
                .px(px(14.0))
                .py(px(12.0))
                .border_b_1()
                .border_color(rth.border())
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(gpui::rems(13.5 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rth.text())
                                        .child("Search"),
                                )
                                .children(count_pill),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id("search-keep-open")
                                        .h(app_th.sz(24.0))
                                        .px(px(7.0))
                                        .rounded(px(6.0))
                                        .bg(if app.reader_prefs.search_keep_open {
                                            with_alpha(rth.accent(), 0.20)
                                        } else {
                                            rth.desk()
                                        })
                                        .border_1()
                                        .border_color(if app.reader_prefs.search_keep_open {
                                            rth.accent()
                                        } else {
                                            rth.border()
                                        })
                                        .flex()
                                        .items_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .text_size(gpui::rems(10.5 / 16.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if app.reader_prefs.search_keep_open {
                                            rth.accent()
                                        } else {
                                            rth.subtle()
                                        })
                                        .tooltip(tip(
                                            "Keep search panel open when clicking the page",
                                            app_th.dark,
                                        ))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reader_prefs.search_keep_open =
                                                !this.reader_prefs.search_keep_open;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        }))
                                        .child("Pin"),
                                )
                                .child(prev_btn)
                                .child(next_btn)
                                .child(close_btn),
                        ),
                )
                .child(div().w_full().min_w_0().child(input_el)),
        )
        .child(body)
        .with_animation(
            ("search-drawer-slide", panel as usize),
            motion::editorial(reduce),
            move |el, t| {
                let dx = if reduce { 0.0 } else { (1.0 - t) * drawer_w };
                let el = el.opacity(t);
                if on_left {
                    el.ml(px(-dx))
                } else {
                    el.mr(px(-dx))
                }
            },
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_more_popover(
    app: &YeduApp,
    open: &crate::store::OpenBook,
    ch_label: &str,
    first_para: &str,
    ch_idx: usize,
    is_bookmarked: bool,
    linux_csd: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let bm_book_id = open.id.clone();
    let bm_label = ch_label.to_owned();
    let bm_excerpt: String = first_para.chars().take(64).collect();
    let hover = with_alpha(rth.muted(), 0.16);
    let autohide = app.reader_prefs.autohide_bar;

    let item = |id: &'static str,
                label: String,
                ic: Icon,
                shortcut: Option<&'static str>,
                active: bool| {
        let fg = if active { rth.accent() } else { rth.text() };
        div()
            .id(id)
            .w_full()
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(7.0))
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(gpui::rems(12.5 / 16.0))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(fg)
                    .child(icon(ic, 14.5, active, fg))
                    .child(label),
            )
            .when_some(shortcut, |d, sc| {
                d.child(
                    div()
                        .text_size(gpui::rems(11.0 / 16.0))
                        .text_color(rth.muted())
                        .child(sc),
                )
            })
    };

    #[cfg(feature = "lastingtales")]
    let lt_row = {
        let lt_book_id = open.id.clone();
        let lt_book_path = open.path.clone();
        let lt_spine = open.current_chapter as u32;
        let linked = app.lt_book_has_active_journey(&lt_book_id);
        let summary = app.lt_book_summary(&lt_book_id);
        let fg = if linked { rth.accent() } else { rth.text() };
        let label = match summary {
            Some(s) => format!("LastingTales ({s})"),
            None => "LastingTales…".to_owned(),
        };
        Some(
            div()
                .id("rmore-lt")
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(7.0))
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(hover))
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(gpui::rems(12.5 / 16.0))
                .font_weight(if linked {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(fg)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.close_reader_overlays();
                    this.lt_open_book(&lt_book_id, &lt_book_path, Some(lt_spine), cx);
                }))
                .child(crate::lastingtales::lt_icon(14.5, fg))
                .child(label),
        )
    };
    #[cfg(not(feature = "lastingtales"))]
    let lt_row: Option<gpui::Stateful<Div>> = None;

    div()
        .id("reader-more-popover")
        .occlude()
        .absolute()
        .top(app_th.sz(52.0))
        .right(reader_popover_right(linux_csd, app_th, 0.0))
        .w(app_th.sz(240.0))
        .p(px(6.0))
        .rounded(px(11.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .font_family(SharedString::from(FONT_UI))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            item(
                "rmore-bookmark",
                if is_bookmarked {
                    "Remove bookmark".to_owned()
                } else {
                    "Bookmark chapter".to_owned()
                },
                Icon::BookBookmark,
                Some("B"),
                is_bookmarked,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let offset = this.current_bookmark_offset();
                let added = this.bookmarks.toggle_bookmark_at(
                    &bm_book_id,
                    ch_idx,
                    offset,
                    bm_label.clone(),
                    bm_excerpt.clone(),
                );
                this.reader_more_open = false;
                this.push_toast(
                    if added {
                        "Bookmarked chapter"
                    } else {
                        "Bookmark removed"
                    },
                    cx,
                );
            })),
        )
        .child(
            item(
                "rmore-focus",
                if autohide {
                    "Exit focus mode".to_owned()
                } else {
                    "Focus mode (auto-hide bar)".to_owned()
                },
                Icon::EyeSlash,
                Some("F"),
                autohide,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.reader_prefs.autohide_bar = !this.reader_prefs.autohide_bar;
                this.reader_bar_hovered = false;
                this.reader_more_open = false;
                this.save_reader_prefs();
                cx.notify();
            })),
        )
        .when_some(lt_row, |d, row| d.child(divider_h(app_th)).child(row))
        .with_animation("more-pop", motion::snappy(reduce), |el, t| el.opacity(t))
}

#[allow(clippy::too_many_arguments)]
fn render_stats_popover(
    app: &YeduApp,
    open: &crate::store::OpenBook,
    linux_csd: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let today = app
        .store
        .summary
        .days
        .get(&app.store.summary.today)
        .copied()
        .unwrap_or_default();
    let goal = app.store.summary.goal;
    let target_mins = goal.map(|g| g.minutes).unwrap_or(0);
    let target_chars = goal.map(|g| g.chars).unwrap_or(0);
    let goal_listening = app.store.summary.goal_listening;
    let base_today_secs = if goal_listening {
        today.read_secs + today.listen_secs
    } else {
        today.read_secs
    };
    let live_unflushed_secs = app.reader_timer.unflushed_read_secs()
        + if goal_listening {
            (app.reader_timer.listen_secs - app.reader_timer.flushed_totals.listen_secs).max(0.0)
        } else {
            0.0
        };
    let total_today_secs = base_today_secs + live_unflushed_secs;
    let base_today_chars = if goal_listening {
        today.read_chars.saturating_add(today.listen_chars)
    } else {
        today.read_chars
    };
    let live_unflushed_chars = app
        .reader_timer
        .chars_read
        .saturating_sub(app.reader_timer.flushed_totals.read_chars)
        .saturating_add(if goal_listening {
            app.reader_timer
                .listen_chars
                .saturating_sub(app.reader_timer.flushed_totals.listen_chars)
        } else {
            0
        });
    let total_today_chars = base_today_chars.saturating_add(live_unflushed_chars);
    let mins_frac = if target_mins > 0 {
        (total_today_secs as f32 / (target_mins as f32 * 60.0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let chars_frac = if target_chars > 0 {
        (total_today_chars as f32 / target_chars as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let frac = if target_mins > 0 && target_chars > 0 {
        mins_frac.min(chars_frac)
    } else if target_mins > 0 {
        mins_frac
    } else if target_chars > 0 {
        chars_frac
    } else {
        0.0
    };
    let paused = app.reader_timer.paused;
    let idle_paused = app.reader_timer.idle_paused;
    let has_session = app.reader_timer.has_session_data();
    let close_hover = with_alpha(rth.muted(), 0.18);

    div()
        .id("reader-stats-pop")
        .occlude()
        .absolute()
        .top(app_th.sz(52.0))
        .right(reader_popover_right(linux_csd, app_th, 72.0))
        .w(app_th.sz(330.0))
        .max_w_full()
        .p(px(16.0))
        .rounded(px(12.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .flex()
        .flex_col()
        .gap(px(12.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.muted())
                        .child("READING SESSION"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .when(has_session, |row| {
                            row.child(
                                button(
                                    "rstat-discard",
                                    "Discard",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    app_th,
                                )
                                .h(app_th.sz(24.0))
                                .px(app_th.sz(7.0))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .tooltip(tip("Discard this session without saving it", app_th.dark))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.discard_reading_session(cx);
                                    },
                                )),
                            )
                        })
                        .child(
                            button(
                                "rstat-pause",
                                if paused {
                                    "Start (P)"
                                } else if idle_paused {
                                    "Resume"
                                } else {
                                    "Stop (P)"
                                },
                                Some(if paused || idle_paused {
                                    Icon::Play
                                } else {
                                    Icon::Pause
                                }),
                                ButtonVariant::Secondary,
                                false,
                                app_th,
                            )
                            .h(app_th.sz(24.0))
                            .px(app_th.sz(8.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_reader_tracking(cx);
                            })),
                        )
                        .child(
                            div()
                                .id("rstat-close-x")
                                .w(app_th.sz(24.0))
                                .h(app_th.sz(24.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.bg(close_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reader_stats_open = false;
                                    cx.notify();
                                }))
                                .child(icon(Icon::X, 13.0, false, rth.muted())),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(16.0))
                .child(progress_ring(
                    frac,
                    (80.0 * app_th.ui_scale).round(),
                    (7.0 * app_th.ui_scale).round(),
                    rth.accent(),
                    with_alpha(rth.muted(), 0.25),
                    div()
                        .text_size(gpui::rems(14.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .child(format!("{:.0}%", frac * 100.0)),
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(gpui::rems(13.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.text())
                                .child(format!("Today: {}", fmt_duration(total_today_secs))),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(rth.subtle())
                                .child({
                                    let speed_audio = app.store.summary.speed_audio;
                                    let eff_secs = if goal_listening {
                                        app.reader_timer.active_secs + app.reader_timer.listen_secs
                                    } else {
                                        app.reader_timer.active_secs
                                    };
                                    let eff_chars = if goal_listening {
                                        app.reader_timer.chars_read + app.reader_timer.listen_chars
                                    } else {
                                        app.reader_timer.chars_read
                                    };
                                    let book_lang = app
                                        .store
                                        .open_book
                                        .as_ref()
                                        .map(|b| b.lang)
                                        .unwrap_or(Lang::Zh);
                                    let unit_labels = reader_unit_labels(book_lang);
                                    let mut parts =
                                        vec![format!("Session: {}", fmt_duration(eff_secs))];
                                    if eff_chars > 0 {
                                        parts.push(format!(
                                            "{} {}",
                                            fmt_int(eff_chars),
                                            unit_labels.short
                                        ));
                                    }
                                    if let Some(spd) = app.reader_timer.cpm_for(speed_audio) {
                                        parts.push(format!(
                                            "{} {}",
                                            fmt_int(spd.round() as u64),
                                            unit_labels.speed
                                        ));
                                    }
                                    parts.join(" · ")
                                }),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(11.5 / 16.0))
                                .text_color(rth.muted())
                                .child(format!(
                                    "Chapter {} of {}",
                                    open.current_chapter + 1,
                                    open.chapters.len()
                                )),
                        ),
                ),
        )
        .child(
            div()
                .pt(px(8.0))
                .border_t_1()
                .border_color(rth.border())
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("rstat-open-settings")
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(12.0 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rth.accent())
                        .hover(|s| s.underline())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_stats_open = false;
                            this.open_settings(SettingsPage::Reading, cx);
                        }))
                        .child("Reading & timing settings…"),
                )
                .child(
                    div()
                        .id("rstat-open-bottombar")
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(rth.muted())
                        .hover(|s| s.text_color(rth.text()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_stats_open = false;
                            this.reader_aa_tab = AaTab::Layout;
                            this.reader_aa_open = true;
                            this.sync_numeric_inputs(cx);
                            cx.notify();
                        }))
                        .child("Bottom bar…"),
                ),
        )
        .with_animation("stats-pop", motion::snappy(reduce), |el, t| el.opacity(t))
}

#[allow(clippy::too_many_arguments)]
fn render_aa_popover(
    app: &YeduApp,
    window: &Window,
    viewport: gpui::Size<Pixels>,
    linux_csd: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let aa_fs_el = app.aa_font_size_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(app_th, window, cx)
            .into_any_element()
    });
    let aa_lh_el = app.aa_line_height_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(app_th, window, cx)
            .into_any_element()
    });
    let aa_para_el = app.aa_paragraph_spacing_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(app_th, window, cx)
            .into_any_element()
    });
    let aa_m_el = app.aa_margins_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(app_th, window, cx)
            .into_any_element()
    });
    let r_track = || {
        div()
            .p(px(3.0))
            .rounded(px(9.0))
            .bg(rth.desk())
            .border_1()
            .border_color(rth.border())
            .flex()
            .items_center()
            .gap(px(2.0))
    };
    let r_seg = |id: &'static str, label: &'static str, active: bool| {
        div()
            .id(id)
            .flex_1()
            .h(app_th.sz(26.0))
            .px(app_th.sz(6.0))
            .rounded(px(6.5))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .bg(if active {
                rth.page()
            } else {
                gpui::transparent_black()
            })
            .border_1()
            .border_color(if active {
                rth.border()
            } else {
                gpui::transparent_black()
            })
            .text_size(gpui::rems(11.5 / 16.0))
            .whitespace_nowrap()
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(if active { rth.accent() } else { rth.subtle() })
            .child(label)
    };
    let r_step = |id: &'static str, label: &'static str| {
        div()
            .id(id)
            .h(app_th.sz(26.0))
            .px(app_th.sz(10.0))
            .rounded(px(7.0))
            .bg(rth.page())
            .border_1()
            .border_color(rth.border())
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.border_color(rth.accent()))
            .text_size(gpui::rems(12.0 / 16.0))
            .whitespace_nowrap()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rth.text())
            .child(label)
    };

    let mut swatches = div()
        .id("aa-theme-swatches")
        .flex()
        .flex_wrap()
        .gap(px(7.0));
    for (i, t) in READER_THEMES.iter().enumerate() {
        let active = app.reader_theme_id == t.id;
        let id_str = t.id;
        swatches = swatches.child(
            div()
                .id(("rtheme-swatch", i))
                .w(app_th.sz(88.0))
                .p(px(7.0))
                .rounded(px(8.0))
                .bg(t.page())
                .border_2()
                .border_color(if active { t.accent() } else { t.border() })
                .cursor(CursorStyle::PointingHand)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reader_theme_id = id_str.to_owned();
                    this.save_reader_prefs();
                    this.notify_dict_popup(cx);
                    cx.notify();
                }))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.ink())
                        .child("夜读 Aa"),
                )
                .child(
                    div()
                        .text_size(gpui::rems(9.5 / 16.0))
                        .text_color(t.muted())
                        .truncate()
                        .child(t.name),
                ),
        );
    }

    for (ci, ct) in app.custom_themes.iter().enumerate() {
        let t = ct.to_reader_theme();
        let active = app.reader_theme_id == ct.id;
        let id_str = ct.id.clone();
        let name_str = ct.name.clone();
        swatches = swatches.child(
            div()
                .id(("rtheme-custom", ci))
                .w(app_th.sz(88.0))
                .p(px(7.0))
                .rounded(px(8.0))
                .bg(t.page())
                .border_2()
                .border_color(if active { t.accent() } else { t.border() })
                .cursor(CursorStyle::PointingHand)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reader_theme_id = id_str.clone();
                    this.save_reader_prefs();
                    this.notify_dict_popup(cx);
                    cx.notify();
                }))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.ink())
                        .child("夜读 ★"),
                )
                .child(
                    div()
                        .text_size(gpui::rems(9.5 / 16.0))
                        .text_color(t.muted())
                        .truncate()
                        .child(name_str),
                ),
        );
    }

    let book_lang = app.store.open_book.as_ref().map_or(Lang::Zh, |b| b.lang);
    // 简/繁 switch: the conversion that shows the book in the other script, if it is Chinese.
    let script = app
        .store
        .open_book
        .as_ref()
        .filter(|b| b.lang.is_zh())
        .and_then(|b| {
            let dir = match &b.script.conversion {
                Some(c) => hanconv::Direction::parse(&c.direction).ok(),
                None => {
                    crate::script_view::book_direction_probing_epub(&b.chapters, b.epub.as_ref())
                }
            }?;
            Some((dir, b.script.shown, b.script.busy))
        });
    let is_custom_active = app
        .custom_themes
        .iter()
        .any(|c| c.id == app.reader_theme_id);
    let active_custom_id = app.reader_theme_id.clone();

    let is_vn = app.reader_layout == ReaderLayoutMode::VisualNovel;
    let active_tab = if app.reader_aa_tab == AaTab::Vn && !is_vn {
        AaTab::Layout
    } else {
        app.reader_aa_tab
    };
    let close_hover = with_alpha(rth.muted(), 0.18);

    let mut tab_strip = r_track()
        .child(
            r_seg("aa-tab-layout", "Layout", active_tab == AaTab::Layout).on_click(cx.listener(
                |this, _, _, cx| {
                    this.reader_aa_tab = AaTab::Layout;
                    cx.notify();
                },
            )),
        )
        .child(
            r_seg("aa-tab-text", "Text", active_tab == AaTab::Text).on_click(cx.listener(
                |this, _, _, cx| {
                    this.reader_aa_tab = AaTab::Text;
                    cx.notify();
                },
            )),
        )
        .child(
            r_seg("aa-tab-theme", "Theme", active_tab == AaTab::Theme).on_click(cx.listener(
                |this, _, _, cx| {
                    this.reader_aa_tab = AaTab::Theme;
                    cx.notify();
                },
            )),
        );
    if is_vn {
        tab_strip = tab_strip.child(r_seg("aa-tab-vn", "VN", active_tab == AaTab::Vn).on_click(
            cx.listener(|this, _, _, cx| {
                this.reader_aa_tab = AaTab::Vn;
                cx.notify();
            }),
        ));
    }

    let mut panel = div()
        .id("reader-aa-popover")
        .occlude()
        .absolute()
        .top(app_th.sz(52.0))
        .right(reader_popover_right(linux_csd, app_th, 28.0))
        .w(app_th.sz(356.0))
        .max_w(px((f32::from(viewport.width) - 28.0).max(280.0)))
        .max_h(px(
            (f32::from(viewport.height) - 72.0 * app_th.ui_scale).max(240.0)
        ))
        .overflow_y_scroll()
        .p(px(16.0))
        .rounded(px(12.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .flex()
        .flex_col()
        .gap(px(12.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.muted())
                        .child("READER APPEARANCE"),
                )
                .child(
                    div()
                        .id("aa-close-x")
                        .w(app_th.sz(24.0))
                        .h(app_th.sz(24.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(close_hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_aa_open = false;
                            this.reader_font_dropdown = None;
                            cx.notify();
                        }))
                        .child(icon(Icon::X, 13.0, false, rth.muted())),
                ),
        )
        .child(tab_strip);

    match active_tab {
        AaTab::Layout => {
            let bb = app.bottom_bar;
            let bb_chip = |id: &'static str, lbl: &'static str, on: bool| {
                div()
                    .id(id)
                    .px(px(8.0))
                    .py(px(3.5))
                    .rounded(px(6.0))
                    .bg(if on {
                        with_alpha(rth.accent(), 0.20)
                    } else {
                        with_alpha(rth.page(), 0.5)
                    })
                    .border_1()
                    .border_color(if on { rth.accent() } else { rth.border() })
                    .cursor(CursorStyle::PointingHand)
                    .text_size(gpui::rems(11.0 / 16.0))
                    .font_weight(if on {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if on { rth.accent() } else { rth.muted() })
                    .child(lbl)
            };
            panel = panel
                .child(
                    div()
                        .text_size(gpui::rems(11.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.muted())
                        .child("PAGE MODE"),
                )
                .child(
                    r_track()
                        .child(
                            r_seg(
                                "rlay-1",
                                "1 Pg",
                                app.reader_layout == ReaderLayoutMode::SinglePage,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::SinglePage, cx);
                            })),
                        )
                        .child(
                            r_seg(
                                "rlay-2",
                                "2 Pg",
                                app.reader_layout == ReaderLayoutMode::TwoPageSpread,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::TwoPageSpread, cx);
                            })),
                        )
                        .child(
                            r_seg(
                                "rlay-sc",
                                "Scroll",
                                app.reader_layout == ReaderLayoutMode::ContinuousScroll,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::ContinuousScroll, cx);
                            })),
                        )
                        .child(
                            r_seg(
                                "rlay-v",
                                "Vert",
                                app.reader_layout == ReaderLayoutMode::Vertical,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::Vertical, cx);
                            })),
                        )
                        .child(
                            r_seg(
                                "rlay-vn",
                                "VN",
                                app.reader_layout == ReaderLayoutMode::VisualNovel,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::VisualNovel, cx);
                            })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Line spacing (×)"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(r_step("rline-dec", "−").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reader_line_height =
                                            ((this.reader_line_height - 0.1).max(1.2) * 10.0)
                                                .round()
                                                / 10.0;
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                )))
                                .child(div().w(app_th.sz(52.0)).child(aa_lh_el))
                                .child(r_step("rline-inc", "+").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reader_line_height =
                                            ((this.reader_line_height + 0.1).min(2.6) * 10.0)
                                                .round()
                                                / 10.0;
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                ))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("rpara-lbl")
                                .min_w_0()
                                .truncate()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .tooltip(tip(
                                    "Space between paragraphs in em (clear or click Auto for default)",
                                    app_th.dark,
                                ))
                                .child("Paragraph spacing (em)"),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .when(app.reader_prefs.paragraph_spacing.is_some(), |d| {
                                    d.child(
                                        r_step("rpara-reset", "Auto")
                                            .px(app_th.sz(7.0))
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .text_color(rth.subtle())
                                            .tooltip(tip("Use default paragraph spacing", app_th.dark))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.reader_prefs.paragraph_spacing = None;
                                                this.save_reader_prefs();
                                                this.close_all_popups();
                                                this.sync_numeric_inputs(cx);
                                                cx.notify();
                                            })),
                                    )
                                })
                                .child(r_step("rpara-dec", "−").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let cur = this.reader_prefs.paragraph_spacing.unwrap_or_else(
                                            || {
                                                let def_em = resolved_paragraph_gap(
                                                    this.reader_font_size,
                                                    None,
                                                ) / this.reader_font_size.max(1.0);
                                                (def_em * 20.0).round() / 20.0
                                            },
                                        );
                                        this.reader_prefs.paragraph_spacing =
                                            Some(((cur - 0.05).max(0.0) * 100.0).round() / 100.0);
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                )))
                                .child(div().w(app_th.sz(52.0)).child(aa_para_el))
                                .child(r_step("rpara-inc", "+").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let cur = this.reader_prefs.paragraph_spacing.unwrap_or_else(
                                            || {
                                                let def_em = resolved_paragraph_gap(
                                                    this.reader_font_size,
                                                    None,
                                                ) / this.reader_font_size.max(1.0);
                                                (def_em * 20.0).round() / 20.0
                                            },
                                        );
                                        this.reader_prefs.paragraph_spacing =
                                            Some(((cur + 0.05).min(2.5) * 100.0).round() / 100.0);
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                ))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Use book’s paragraph spacing"),
                        )
                        .child(
                            toggle_switch(
                                "aa-book-para-sp",
                                app.reader_prefs.use_book_paragraph_spacing,
                                app_th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_prefs.use_book_paragraph_spacing =
                                    !this.reader_prefs.use_book_paragraph_spacing;
                                this.reader_pages_cache_key = None;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Margins (×)"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(r_step("rmarg-dec", "−").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reader_prefs.margins =
                                            ((this.reader_prefs.margins - 0.1).max(0.6) * 10.0)
                                                .round()
                                                / 10.0;
                                        this.reader_prefs.margins_h = None;
                                        this.reader_prefs.margins_v = None;
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                )))
                                .child(div().w(app_th.sz(52.0)).child(aa_m_el))
                                .child(r_step("rmarg-inc", "+").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reader_prefs.margins =
                                            ((this.reader_prefs.margins + 0.1).min(1.6) * 10.0)
                                                .round()
                                                / 10.0;
                                        this.reader_prefs.margins_h = None;
                                        this.reader_prefs.margins_v = None;
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                ))),
                        ),
                )
                .child({
                    let (mh, mv) = app.effective_reader_margins_hv();
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(rth.subtle())
                                        .child(format!("H {mh:.1}×")),
                                )
                                .child(r_step("rmh-dec", "−").px(px(6.0)).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let cur = this
                                            .reader_prefs
                                            .margins_h
                                            .unwrap_or(this.reader_prefs.margins);
                                        this.reader_prefs.margins_h =
                                            Some(((cur - 0.1).max(0.5) * 10.0).round() / 10.0);
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                )))
                                .child(r_step("rmh-inc", "+").px(px(6.0)).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let cur = this
                                            .reader_prefs
                                            .margins_h
                                            .unwrap_or(this.reader_prefs.margins);
                                        this.reader_prefs.margins_h =
                                            Some(((cur + 0.1).min(2.0) * 10.0).round() / 10.0);
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                ))),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(rth.subtle())
                                        .child(format!("V {mv:.1}×")),
                                )
                                .child(r_step("rmv-dec", "−").px(px(6.0)).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let cur = this
                                            .reader_prefs
                                            .margins_v
                                            .unwrap_or(this.reader_prefs.margins);
                                        this.reader_prefs.margins_v =
                                            Some(((cur - 0.1).max(0.5) * 10.0).round() / 10.0);
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                )))
                                .child(r_step("rmv-inc", "+").px(px(6.0)).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let cur = this
                                            .reader_prefs
                                            .margins_v
                                            .unwrap_or(this.reader_prefs.margins);
                                        this.reader_prefs.margins_v =
                                            Some(((cur + 0.1).min(2.0) * 10.0).round() / 10.0);
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                ))),
                        )
                })
                .child({
                    let pw = app.reader_prefs.page_width.unwrap_or(780.0).round() as i32;
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child(format!("Max line width ({pw} px)")),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(r_step("rpw-dec", "−").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let w = this.reader_prefs.page_width.unwrap_or(780.0);
                                        this.reader_prefs.page_width =
                                            Some((w - 40.0).max(480.0));
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                )))
                                .child(r_step("rpw-inc", "+").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let w = this.reader_prefs.page_width.unwrap_or(780.0);
                                        this.reader_prefs.page_width =
                                            Some((w + 40.0).min(1120.0));
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                ))),
                        )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Auto-hide toolbar (Focus mode)"),
                        )
                        .child(
                            toggle_switch("aa-focus-mode", app.reader_prefs.autohide_bar, app_th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reader_prefs.autohide_bar =
                                        !this.reader_prefs.autohide_bar;
                                    this.reader_bar_hovered = false;
                                    this.save_reader_prefs();
                                    cx.notify();
                                })),
                        ),
                )
                .when_some(script, |d, (dir, shown, busy)| {
                    let target = crate::script_view::target_label(dir);
                    let script_name = crate::script_view::target_name(dir);
                    let caption = if busy {
                        "Converting the whole book…".to_owned()
                    } else if shown {
                        format!("Showing {script_name}. Click again for the original.")
                    } else {
                        format!("Show this book in {script_name}.")
                    };
                    let official = app.reader_prefs.official_forms;
                    d.child(
                        div()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(rth.border())
                            .text_size(gpui::rems(11.0 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rth.muted())
                            .child("SCRIPT"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("aa-script-toggle")
                                    .w(app_th.sz(40.0))
                                    .h(app_th.sz(30.0))
                                    .flex_none()
                                    .rounded(px(7.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .bg(if shown {
                                        with_alpha(rth.accent(), 0.22)
                                    } else {
                                        rth.page()
                                    })
                                    .border_1()
                                    .border_color(if shown { rth.accent() } else { rth.border() })
                                    .hover(|s| s.border_color(rth.accent()))
                                    .text_size(gpui::rems(15.0 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if shown { rth.accent() } else { rth.text() })
                                    .opacity(if busy { 0.55 } else { 1.0 })
                                    .child(target)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_reader_script(cx);
                                    })),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .text_size(px(12.0))
                                    .text_color(rth.subtle())
                                    .child(caption),
                            ),
                    )
                    .when(dir == hanconv::Direction::S2tw, |d| {
                        d.child(
                            r_track()
                                .child(r_seg("script-common", "台 秘 了解", !official).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.set_script_official_forms(false, cx)
                                    }),
                                ))
                                .child(r_seg("script-official", "臺 祕 瞭解", official).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.set_script_official_forms(true, cx)
                                    }),
                                )),
                        )
                    })
                })
                .when(book_lang.is_latin(), |col| {
                    col.child(
                        div()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(rth.border())
                            .text_size(gpui::rems(11.0 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rth.muted())
                            .child("HYPHENATION"),
                    )
                    .child(
                        hanstat_reading_core::typeset::HyphenationMode::ALL
                            .into_iter()
                            .fold(r_track(), |track, mode| {
                                let id: &'static str = match mode {
                                    hanstat_reading_core::typeset::HyphenationMode::Auto => {
                                        "lat-hyph-auto"
                                    }
                                    hanstat_reading_core::typeset::HyphenationMode::Manual => {
                                        "lat-hyph-manual"
                                    }
                                    hanstat_reading_core::typeset::HyphenationMode::Off => {
                                        "lat-hyph-off"
                                    }
                                };
                                track.child(
                                    r_seg(
                                        id,
                                        mode.title(),
                                        app.reader_prefs.latin_hyphenation == mode,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.reader_prefs.latin_hyphenation = mode;
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.5 / 16.0))
                                    .text_color(rth.text())
                                    .child("Optical margins"),
                            )
                            .child(
                                toggle_switch(
                                    "lat-opt-tog",
                                    app.reader_prefs.latin_optical_margins,
                                    app_th,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reader_prefs.latin_optical_margins =
                                        !this.reader_prefs.latin_optical_margins;
                                    this.reader_pages_cache_key = None;
                                    this.save_reader_prefs();
                                    cx.notify();
                                })),
                            ),
                    )
                })
                .child(
                    div()
                        .pt(px(8.0))
                        .border_t_1()
                        .border_color(rth.border())
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child("BOTTOM BAR"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(5.0))
                                .child(bb_chip("bb-pg", "Page", bb.page_number).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.bottom_bar.page_number = !this.bottom_bar.page_number;
                                        this.bottom_bar.save();
                                        cx.notify();
                                    }),
                                ))
                                .child(bb_chip("bb-ses", "Session", bb.session_time).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.bottom_bar.session_time =
                                            !this.bottom_bar.session_time;
                                        this.bottom_bar.save();
                                        cx.notify();
                                    }),
                                ))
                                .child({
                                    let ul = reader_unit_labels(book_lang);
                                    bb_chip("bb-ses-c", ul.session_chip, bb.session_chars)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.session_chars =
                                                !this.bottom_bar.session_chars;
                                            this.bottom_bar.save();
                                            cx.notify();
                                        }))
                                })
                                .child({
                                    let ul = reader_unit_labels(book_lang);
                                    bb_chip("bb-spd", ul.speed_chip, bb.session_speed).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.session_speed =
                                                !this.bottom_bar.session_speed;
                                            this.bottom_bar.save();
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child(
                                    bb_chip("bb-ch", "Chapter ETA", bb.chapter_time_left)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.chapter_time_left =
                                                !this.bottom_bar.chapter_time_left;
                                            this.bottom_bar.save();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    bb_chip("bb-bk", "Book ETA", bb.book_time_left).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.book_time_left =
                                                !this.bottom_bar.book_time_left;
                                            this.bottom_bar.save();
                                            cx.notify();
                                        }),
                                    ),
                                )
                                .child(bb_chip("bb-ch-pct", "Chapter %", bb.chapter_percent).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.bottom_bar.chapter_percent =
                                            !this.bottom_bar.chapter_percent;
                                        this.bottom_bar.save();
                                        cx.notify();
                                    }),
                                ))
                                .child(bb_chip("bb-bk-pct", "Book %", bb.book_percent).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.bottom_bar.book_percent =
                                            !this.bottom_bar.book_percent;
                                        this.bottom_bar.save();
                                        cx.notify();
                                    }),
                                ))
                                .child({
                                    let ul = reader_unit_labels(book_lang);
                                    bb_chip("bb-ch-c", ul.chapter_chip, bb.chapter_chars).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.chapter_chars =
                                                !this.bottom_bar.chapter_chars;
                                            this.bottom_bar.save();
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child({
                                    let ul = reader_unit_labels(book_lang);
                                    bb_chip("bb-bk-c", ul.book_chip, bb.book_chars).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.book_chars = !this.bottom_bar.book_chars;
                                            this.bottom_bar.save();
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child(bb_chip("bb-goal", "Goal bar", bb.goal_bar).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.bottom_bar.goal_bar = !this.bottom_bar.goal_bar;
                                        this.bottom_bar.save();
                                        cx.notify();
                                    }),
                                )),
                        ),
                );
        }
        AaTab::Vn => {
            let vn = &app.reader_prefs.vn;
            let card_w = app.reader_prefs.page_width.unwrap_or(780.0).round() as i32;
            let cps = vn.reveal_cps.clamp(15.0, 120.0).round() as i32;
            let vn_toggle = |id: &'static str, on: bool| toggle_switch(id, on, app_th);
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(9.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rth.subtle())
                            .child("Text style"),
                    )
                    .child(
                        r_track().children(
                            [
                                ("style-wisteria", "Wisteria", VnStyle::Wisteria),
                                ("style-afterglow", "Afterglow", VnStyle::Afterglow),
                                ("style-moon", "Moon Gate", VnStyle::MoonGate),
                            ]
                            .into_iter()
                            .map(|(id, label, style)| {
                                r_seg(id, label, vn.style == style).on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.reader_prefs.vn.style = style;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .when(vn.style == VnStyle::MoonGate && app.vn_art.movable(), |d| {
                        d.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rth.subtle())
                                .child("Drag the image inside the circle to frame it."),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(12.0))
                            .text_color(rth.subtle())
                            .child("Background for this book")
                            .child(r_step("vn-import", "Import image…").on_click(
                                cx.listener(|this, _, _, cx| this.import_vn_background(cx)),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(rth.text())
                                            .child("Use chapter illustrations"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rth.subtle())
                                            .child("Shows Moonlight until the first illustration."),
                                    ),
                            )
                            .child(
                                toggle_switch(
                                    "vn-chapter",
                                    app.vn_background() == "chapter",
                                    app_th,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let next = if this.vn_background() == "chapter" {
                                            "moon"
                                        } else {
                                            "chapter"
                                        };
                                        this.select_vn_background(next.into(), cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rth.text())
                            .child("Solid background · Reader theme"),
                    )
                    .child(
                        r_track().children(
                            [
                                ("page", "Paper", rth.page()),
                                ("desk", "Margins", rth.desk()),
                                ("bar", "Toolbar", rth.bar()),
                            ]
                            .into_iter()
                            .map(|(id, label, color)| {
                                r_seg(id, label, app.vn_background() == id)
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .size(px(14.0))
                                            .flex_none()
                                            .rounded_full()
                                            .bg(color)
                                            .border_1()
                                            .border_color(rth.muted()),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_vn_background(id.into(), cx);
                                    }))
                            }),
                        ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rth.text())
                            .child("Background images"),
                    )
                    .child(
                        div().flex().flex_wrap().gap(px(7.0)).children(
                            app.vn_art
                                .previews
                                .iter()
                                .enumerate()
                                .map(|(i, (key, label, art))| {
                                    let active = key == app.vn_background();
                                    let key = key.clone();
                                    let own =
                                        (YeduApp::is_own_background(&key)).then(|| key.clone());
                                    div()
                                        .id(("vn-preview", i))
                                        .relative()
                                        .w(gpui::relative(0.30))
                                        .rounded(px(8.0))
                                        .bg(rth.desk())
                                        .border_2()
                                        .border_color(if active {
                                            rth.accent()
                                        } else {
                                            rth.border()
                                        })
                                        .overflow_hidden()
                                        .cursor(CursorStyle::PointingHand)
                                        .child(
                                            img(art.clone())
                                                .h(px(47.0))
                                                .w_full()
                                                .object_fit(ObjectFit::Cover),
                                        )
                                        .child(
                                            div()
                                                .py(px(3.0))
                                                .text_center()
                                                .text_color(if active {
                                                    rth.accent()
                                                } else {
                                                    rth.subtle()
                                                })
                                                .text_size(px(11.0))
                                                .child(label.clone()),
                                        )
                                        .when_some(own, |d, id| {
                                            d.child(
                                                div()
                                                    .id(("vn-preview-del", i))
                                                    .absolute()
                                                    .top(px(3.0))
                                                    .right(px(3.0))
                                                    .p(px(3.0))
                                                    .rounded(px(4.0))
                                                    .bg(rth.desk())
                                                    .tooltip(tip(
                                                        "Delete imported background",
                                                        app_th.dark,
                                                    ))
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation()
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.ask_delete_file(
                                                            "vn_bg",
                                                            id.clone(),
                                                            String::new(),
                                                            cx,
                                                        );
                                                    }))
                                                    .child(icon(
                                                        Icon::Trash,
                                                        11.0,
                                                        false,
                                                        rth.muted(),
                                                    )),
                                            )
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.select_vn_background(key.clone(), cx);
                                        }))
                                }),
                        ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rth.text())
                            .child("Text per slide"),
                    )
                    .children(
                        [
                            [
                                ("vn-g1", "1 sentence", VnGrouping::OneSentence),
                                ("vn-g2", "2 sentences", VnGrouping::TwoSentences),
                            ],
                            [
                                ("vn-g3", "3 sentences", VnGrouping::ThreeSentences),
                                ("vn-gp", "Whole paragraph", VnGrouping::Paragraph),
                            ],
                        ]
                        .into_iter()
                        .map(|row| {
                            r_track().children(row.into_iter().map(|(id, label, grouping)| {
                                r_seg(id, label, vn.grouping == grouping).on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.reader_prefs.vn.grouping = grouping;
                                        this.update_vn_slicing(cx);
                                    },
                                ))
                            }))
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child("Keep quoted dialogue together"),
                            )
                            .child(vn_toggle("vn-keep-dlg", vn.keep_dialogue).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.reader_prefs.vn.keep_dialogue =
                                        !this.reader_prefs.vn.keep_dialogue;
                                    this.update_vn_slicing(cx);
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child("Card position"),
                            )
                            .child(
                                r_track()
                                    .w(app_th.sz(150.0))
                                    .child(
                                        r_seg(
                                            "vn-pos-c",
                                            "Centre",
                                            vn.placement == VnPlacement::Center,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.reader_prefs.vn.placement =
                                                    VnPlacement::Center;
                                                this.save_reader_prefs();
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        r_seg(
                                            "vn-pos-b",
                                            "Bottom",
                                            vn.placement == VnPlacement::Bottom,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.reader_prefs.vn.placement =
                                                    VnPlacement::Bottom;
                                                this.save_reader_prefs();
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child("Context lines"),
                            )
                            .child(
                                r_track()
                                    .w(app_th.sz(150.0))
                                    .child(
                                        r_seg("vn-ctx-0", "Off", vn.context_lines == 0).on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.reader_prefs.vn.context_lines = 0;
                                                this.save_reader_prefs();
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(r_seg("vn-ctx-1", "1", vn.context_lines == 1).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.reader_prefs.vn.context_lines = 1;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(r_seg("vn-ctx-2", "2", vn.context_lines >= 2).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.reader_prefs.vn.context_lines = 2;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child(if vn.typewriter {
                                        format!("Typewriter · {cps}/s")
                                    } else {
                                        "Typewriter reveal".to_owned()
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .when(vn.typewriter, |r| {
                                        r.child(r_step("vn-cps-dec", "−").on_click(cx.listener(
                                            |this, _, _, cx| {
                                                this.reader_prefs.vn.reveal_cps =
                                                    (this.reader_prefs.vn.reveal_cps - 5.0)
                                                        .max(15.0);
                                                this.save_reader_prefs();
                                                cx.notify();
                                            },
                                        )))
                                        .child(
                                            r_step("vn-cps-inc", "+").on_click(cx.listener(
                                                |this, _, _, cx| {
                                                    this.reader_prefs.vn.reveal_cps =
                                                        (this.reader_prefs.vn.reveal_cps + 5.0)
                                                            .min(120.0);
                                                    this.save_reader_prefs();
                                                    cx.notify();
                                                },
                                            )),
                                        )
                                    })
                                    .child(vn_toggle("vn-tw-tog", vn.typewriter).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.reader_prefs.vn.typewriter =
                                                !this.reader_prefs.vn.typewriter;
                                            this.vn_reveal_start = None;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child("Click card or stage to advance"),
                            )
                            .child(vn_toggle("vn-click-adv", vn.click_to_advance).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.reader_prefs.vn.click_to_advance =
                                        !this.reader_prefs.vn.click_to_advance;
                                    this.save_reader_prefs();
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .text_color(rth.text())
                            .text_size(px(12.0))
                            .child("Speaker nameplates")
                            .child(vn_toggle("vn-names", vn.nameplates).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.reader_prefs.vn.nameplates =
                                        !this.reader_prefs.vn.nameplates;
                                    this.save_reader_prefs();
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .text_color(rth.text())
                            .text_size(px(12.0))
                            .child("Scene transitions")
                            .child(vn_toggle("vn-fade", vn.transitions).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.reader_prefs.vn.transitions =
                                        !this.reader_prefs.vn.transitions;
                                    this.save_reader_prefs();
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .text_color(rth.text())
                            .text_size(px(12.0))
                            .child("Auto-advance")
                            .child(
                                vn_toggle("vn-run", app.vn_auto.running).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if this.vn_auto.running {
                                            this.stop_vn_auto();
                                        } else {
                                            this.vn_auto.running = true;
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        r_track().children(
                            [
                                ("vn-delay", "Reading delay", false),
                                ("vn-speech", "After speech", true),
                            ]
                            .into_iter()
                            .map(|(id, label, voice)| {
                                r_seg(id, label, vn.auto_voice == voice).on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        let running = this.vn_auto.running;
                                        this.stop_vn_auto();
                                        this.vn_auto.running = running;
                                        this.reader_prefs.vn.auto_voice = voice;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_color(rth.text())
                            .text_size(px(12.0))
                            .child(format!(
                                "{} · {} s",
                                if vn.auto_voice {
                                    "Image delay"
                                } else {
                                    "Reading delay"
                                },
                                vn.auto_seconds.clamp(1, 30)
                            ))
                            .child(
                                div().flex().gap(px(5.0)).children(
                                    [("vn-slower", "−", -1i16), ("vn-faster", "+", 1)]
                                        .into_iter()
                                        .map(|(id, label, delta)| {
                                            r_step(id, label).on_click(cx.listener(
                                                move |this, _, _, cx| {
                                                    this.reader_prefs.vn.auto_seconds = (i16::from(
                                                        this.reader_prefs.vn.auto_seconds,
                                                    ) + delta)
                                                        .clamp(1, 30)
                                                        as u8;
                                                    this.save_reader_prefs();
                                                    cx.notify();
                                                },
                                            ))
                                        }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child("Speak each line and pause"),
                            )
                            .child(vn_toggle("vn-voice-step", vn.voice_on_step).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.tts.stop();
                                    this.reader_tts_playing = false;
                                    this.reader_prefs.vn.voice_on_step =
                                        !this.reader_prefs.vn.voice_on_step;
                                    this.save_reader_prefs();
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_color(rth.text())
                            .text_size(px(12.0))
                            .child("Vertical text inside VN card")
                            .child(
                                vn_toggle("vn-vert-tog", app.reader_prefs.vn_vertical).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.reader_prefs.vn_vertical =
                                            !this.reader_prefs.vn_vertical;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child(format!("Card width · {card_w} px")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
                                    .child(r_step("vn-cw-dec", "−").on_click(cx.listener(
                                        |this, _, _, cx| {
                                            let w = this.reader_prefs.page_width.unwrap_or(780.0);
                                            this.reader_prefs.page_width =
                                                Some((w - 40.0).max(480.0));
                                            this.save_reader_prefs();
                                            cx.notify();
                                        },
                                    )))
                                    .child(r_step("vn-cw-inc", "+").on_click(cx.listener(
                                        |this, _, _, cx| {
                                            let w = this.reader_prefs.page_width.unwrap_or(780.0);
                                            this.reader_prefs.page_width =
                                                Some((w + 40.0).min(1100.0));
                                            this.save_reader_prefs();
                                            cx.notify();
                                        },
                                    ))),
                            ),
                    ),
            );
        }
        AaTab::Text => {
            panel = panel
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Text size (px)"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(r_step("rfont-dec", "−").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reader_font_size =
                                            (this.reader_font_size - 2.0).max(12.0);
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                )))
                                .child(div().w(app_th.sz(52.0)).child(aa_fs_el))
                                .child(r_step("rfont-inc", "+").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reader_font_size =
                                            (this.reader_font_size + 2.0).min(40.0);
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                ))),
                        ),
                )
                .child(
                    div()
                        .text_size(gpui::rems(11.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.muted())
                        .child("WORD HIGHLIGHTING"),
                )
                .child(
                    r_track()
                        .child(
                            r_seg(
                                "wh-off",
                                WordHighlightMode::Off.label(),
                                app.reader_word_highlights == WordHighlightMode::Off,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::Off;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            r_seg(
                                "wh-unk",
                                WordHighlightMode::UnknownOnly.label(),
                                app.reader_word_highlights == WordHighlightMode::UnknownOnly,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::UnknownOnly;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            r_seg(
                                "wh-anki",
                                WordHighlightMode::ByAnkiStatus.label(),
                                app.reader_word_highlights == WordHighlightMode::ByAnkiStatus,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::ByAnkiStatus;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        ),
                )
                .when(
                    app.reader_word_highlights != WordHighlightMode::Off,
                    |col| {
                        let ul = app.reader_prefs.highlight_underline;
                        let mask = app.reader_prefs.highlight_statuses;
                        col.child(
                            r_track()
                                .child(r_seg("wh-style-bg", "Background", !ul).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.reader_prefs.highlight_underline = false;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }),
                                ))
                                .child(r_seg("wh-style-ul", "Underline", ul).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.reader_prefs.highlight_underline = true;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .when(
                            app.reader_word_highlights == WordHighlightMode::ByAnkiStatus,
                            |c| {
                                use crate::reader_state::{
                                    HL_STATUS_LEARNING, HL_STATUS_MATURE, HL_STATUS_NEW,
                                    HL_STATUS_NOT_IN_ANKI, HL_STATUS_YOUNG,
                                };
                                let chips: [(&str, &str, u8); 5] = [
                                    ("wh-st-not", "Not in Anki", HL_STATUS_NOT_IN_ANKI),
                                    ("wh-st-new", "New", HL_STATUS_NEW),
                                    ("wh-st-lrn", "Learning", HL_STATUS_LEARNING),
                                    ("wh-st-yng", "Young", HL_STATUS_YOUNG),
                                    ("wh-st-mat", "Mature", HL_STATUS_MATURE),
                                ];
                                let mut row = div().flex().flex_wrap().gap(px(4.0));
                                for (cid, lbl, bit) in chips {
                                    let on = (mask & bit) != 0;
                                    row = row.child(
                                        div()
                                            .id(cid)
                                            .px(px(7.0))
                                            .py(px(3.0))
                                            .rounded(px(5.0))
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .cursor(CursorStyle::PointingHand)
                                            .bg(if on {
                                                with_alpha(rth.accent(), 0.22)
                                            } else {
                                                rth.desk()
                                            })
                                            .border_1()
                                            .border_color(if on {
                                                with_alpha(rth.accent(), 0.55)
                                            } else {
                                                rth.border()
                                            })
                                            .text_color(if on { rth.text() } else { rth.muted() })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.reader_prefs.highlight_statuses ^= bit;
                                                this.save_reader_prefs();
                                                cx.notify();
                                            }))
                                            .child(lbl),
                                    );
                                }
                                c.child(row)
                            },
                        )
                    },
                )
                .when(
                    app.store.open_book.as_ref().is_some_and(|b| b.lang.is_ja()),
                    |col| {
                        col.child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child("FURIGANA"),
                        )
                        .child(
                            r_track()
                                .child(
                                    r_seg(
                                        "ja-furi-unk",
                                        FuriganaMode::UnknownOnly.label(),
                                        app.reader_furigana == FuriganaMode::UnknownOnly,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.reader_furigana = FuriganaMode::UnknownOnly;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    r_seg(
                                        "ja-furi-all",
                                        FuriganaMode::AllKanji.label(),
                                        app.reader_furigana == FuriganaMode::AllKanji,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.reader_furigana = FuriganaMode::AllKanji;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    r_seg(
                                        "ja-furi-off",
                                        FuriganaMode::Off.label(),
                                        app.reader_furigana == FuriganaMode::Off,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.reader_furigana = FuriganaMode::Off;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                    },
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Show pronunciation guides (<ruby>)"),
                        )
                        .child(
                            toggle_switch("aa-show-ruby", app.reader_prefs.show_ruby, app_th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reader_prefs.show_ruby = !this.reader_prefs.show_ruby;
                                    this.save_reader_prefs();
                                    cx.notify();
                                })),
                        ),
                )
                .child({
                    let default_trad = app.store.open_book.as_ref().is_some_and(|b| {
                        b.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant
                    });
                    let font_trad = match app.reader_font_script_override {
                        Some(hanstat_reading_core::typeset::ScriptLang::ZhHant) => true,
                        Some(hanstat_reading_core::typeset::ScriptLang::ZhHans) => false,
                        _ => default_trad,
                    };
                    let slots: &[ReaderFontSlot] = if book_lang.is_latin() {
                        &[ReaderFontSlot::Serif, ReaderFontSlot::Sans]
                    } else {
                        &[
                            ReaderFontSlot::Serif,
                            ReaderFontSlot::Sans,
                            ReaderFontSlot::Kai,
                        ]
                    };
                    let mut font_section = div()
                        .flex()
                        .flex_col()
                        .gap(px(7.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rth.muted())
                                        .child("FONTS"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .child(
                                            r_step("rfont-add-file", "+ Add…")
                                                .h(app_th.sz(22.0))
                                                .px(app_th.sz(7.0))
                                                .text_size(gpui::rems(10.5 / 16.0))
                                                .tooltip(tip(
                                                    "Import a .ttf, .otf, or .ttc font file",
                                                    app_th.dark,
                                                ))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.import_user_font_dialog(cx);
                                                })),
                                        )
                                        .child(
                                            r_track()
                                                .child(
                                                    r_seg(
                                                        "rfont-body-serif",
                                                        "Serif",
                                                        !app.reader_prefs.sans_default,
                                                    )
                                                    .px(app_th.sz(8.0))
                                                    .h(app_th.sz(22.0))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if this.reader_prefs.sans_default {
                                                            this.reader_prefs.sans_default = false;
                                                            this.save_reader_prefs();
                                                            this.reader_pages_cache_key = None;
                                                            cx.notify();
                                                        }
                                                    })),
                                                )
                                                .child(
                                                    r_seg(
                                                        "rfont-body-sans",
                                                        "Sans",
                                                        app.reader_prefs.sans_default,
                                                    )
                                                    .px(app_th.sz(8.0))
                                                    .h(app_th.sz(22.0))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if !this.reader_prefs.sans_default {
                                                            this.reader_prefs.sans_default = true;
                                                            this.save_reader_prefs();
                                                            this.reader_pages_cache_key = None;
                                                            cx.notify();
                                                        }
                                                    })),
                                                ),
                                        ),
                                ),
                        )
                        .when(book_lang.is_zh(), |d| {
                            d.child(
                                r_track()
                                    .child(
                                        r_seg("rfont-zh-hans", "简体 (zh-Hans)", !font_trad)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.reader_font_script_override = Some(
                                                hanstat_reading_core::typeset::ScriptLang::ZhHans,
                                            );
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        r_seg("rfont-zh-hant", "繁體 (zh-Hant)", font_trad)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.reader_font_script_override = Some(
                                                hanstat_reading_core::typeset::ScriptLang::ZhHant,
                                            );
                                                cx.notify();
                                            })),
                                    ),
                            )
                        });

                    for &slot in slots {
                        let is_open = app.reader_font_dropdown == Some(slot);
                        // Korean books take Chinese fonts in the Kai slot.
                        let want = if book_lang.is_ko() && slot == ReaderFontSlot::Kai {
                            Lang::Zh
                        } else {
                            book_lang
                        };
                        let explicit =
                            slot_pref_for_script(&app.reader_prefs, slot, book_lang, font_trad);
                        let active_name = crate::fonts::chosen_slot_font_name_for_script(
                            &app.reader_prefs,
                            &app.reader_fonts,
                            slot,
                            book_lang,
                            font_trad,
                        );
                        let default_name =
                            default_font_for_slot(&app.reader_fonts, slot, book_lang);
                        let preview_sample = font_preview_sample(want, font_trad);
                        let shown_label = app
                            .reader_fonts
                            .iter()
                            .find(|f| f.name.eq_ignore_ascii_case(&active_name))
                            .map(|f| f.label())
                            .unwrap_or_else(|| active_name.clone());
                        let btn_hover = with_alpha(rth.muted(), 0.16);
                        let item_hover = with_alpha(rth.muted(), 0.16);
                        let item_active_bg = with_alpha(rth.accent(), 0.16);

                        let mut row_wrap = div().flex().flex_col().gap(px(4.0)).child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id(("rfont-lbl", slot as usize))
                                        .w(app_th.sz(68.0))
                                        .flex_none()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .text_color(rth.subtle())
                                        .when(slot == ReaderFontSlot::Kai, |d| {
                                            d.tooltip(tip(
                                        if book_lang.is_ja() {
                                            "For textbook-style text (教科書体)"
                                        } else {
                                            "For Kai (楷), Fangsong (仿宋), and Chinese emphasis"
                                        },
                                        app_th.dark,
                                    ))
                                        })
                                        .child(
                                            if book_lang.is_ja() && slot == ReaderFontSlot::Kai {
                                                "Textbook"
                                            } else {
                                                slot.label()
                                            },
                                        ),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "rfont-dd-{}",
                                            slot.id_suffix()
                                        )))
                                        .flex_1()
                                        .min_w_0()
                                        .h(app_th.sz(28.0))
                                        .px(app_th.sz(9.0))
                                        .rounded(px(7.0))
                                        .bg(rth.desk())
                                        .border_1()
                                        .border_color(if is_open {
                                            rth.accent()
                                        } else {
                                            rth.border()
                                        })
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(move |s| s.bg(btn_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.reader_font_dropdown =
                                                if this.reader_font_dropdown == Some(slot) {
                                                    None
                                                } else {
                                                    Some(slot)
                                                };
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(gpui::rems(12.0 / 16.0))
                                                .text_color(rth.text())
                                                .child(shown_label),
                                        )
                                        .child(icon(
                                            if is_open {
                                                Icon::CaretUp
                                            } else {
                                                Icon::CaretDown
                                            },
                                            11.0,
                                            false,
                                            rth.muted(),
                                        )),
                                ),
                        );

                        if is_open {
                            let matching: Vec<_> =
                                app.reader_fonts.iter().filter(|f| f.fits(want)).collect();
                            let is_default_sel = explicit.is_none();
                            let mut menu = div()
                                .id(SharedString::from(format!(
                                    "rfont-menu-{}",
                                    slot.id_suffix()
                                )))
                                .max_h(px(210.0))
                                .overflow_y_scroll()
                                .p(px(4.0))
                                .rounded(px(8.0))
                                .bg(rth.desk())
                                .border_1()
                                .border_color(rth.border())
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "rfont-opt-default-{}",
                                            slot.id_suffix()
                                        )))
                                        .px(px(8.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(if is_default_sel {
                                            item_active_bg
                                        } else {
                                            with_alpha(rth.desk(), 0.0)
                                        })
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(move |s| s.bg(item_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_reader_font(slot, None, cx);
                                        }))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(gpui::rems(12.0 / 16.0))
                                                .font_weight(if is_default_sel {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if is_default_sel {
                                                    rth.accent()
                                                } else {
                                                    rth.subtle()
                                                })
                                                .child(format!("Default ({default_name})")),
                                        )
                                        .when(is_default_sel, |d| {
                                            d.child(icon(Icon::Check, 11.0, false, rth.accent()))
                                        }),
                                );

                            for (fi, fam) in matching.iter().enumerate() {
                                let fam_name = fam.name.clone();
                                let fam_name_del = fam.name.clone();
                                let fam_label = fam.label();
                                let fam_render = SharedString::from(fam.render_family().to_owned());
                                let user_imported = fam.is_user_imported();
                                let selected =
                                    explicit.is_some_and(|e| e.eq_ignore_ascii_case(&fam_name));
                                menu = menu.child(
                                    div()
                                        .id((
                                            SharedString::from(format!(
                                                "rfont-opt-{}",
                                                slot.id_suffix()
                                            )),
                                            fi,
                                        ))
                                        .px(px(8.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(if selected {
                                            item_active_bg
                                        } else {
                                            with_alpha(rth.desk(), 0.0)
                                        })
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(move |s| s.bg(item_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_reader_font(slot, Some(fam_name.clone()), cx);
                                        }))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(1.0))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_size(gpui::rems(12.0 / 16.0))
                                                        .font_weight(if selected {
                                                            FontWeight::SEMIBOLD
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(if selected {
                                                            rth.accent()
                                                        } else {
                                                            rth.text()
                                                        })
                                                        .child(fam_label),
                                                )
                                                .child(
                                                    div()
                                                        .font_family(fam_render)
                                                        .truncate()
                                                        .text_size(gpui::rems(11.0 / 16.0))
                                                        .text_color(rth.muted())
                                                        .child(preview_sample),
                                                ),
                                        )
                                        .when(user_imported, |d| {
                                            d.child(
                                                div()
                                                    .id((
                                                        SharedString::from(format!(
                                                            "rfont-del-{}",
                                                            slot.id_suffix()
                                                        )),
                                                        fi,
                                                    ))
                                                    .p(px(3.0))
                                                    .rounded(px(4.0))
                                                    .cursor(CursorStyle::PointingHand)
                                                    .tooltip(tip(
                                                        "Remove imported font",
                                                        app_th.dark,
                                                    ))
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation()
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.ask_delete_file(
                                                            "font",
                                                            fam_name_del.clone(),
                                                            fam_name_del.clone(),
                                                            cx,
                                                        );
                                                    }))
                                                    .child(icon(
                                                        Icon::Trash,
                                                        11.0,
                                                        false,
                                                        rth.muted(),
                                                    )),
                                            )
                                        })
                                        .when(selected, |d| {
                                            d.child(icon(Icon::Check, 11.0, false, rth.accent()))
                                        }),
                                );
                            }
                            // Curated downloadable fonts for this language not yet installed
                            let dl_offers: Vec<&'static hanstat::models::Model> =
                                hanstat::models::all()
                                    .into_iter()
                                    .filter(|m| {
                                        hanstat::models::FONT_DOWNLOADS.iter().any(|spec| {
                                            spec.model.id == m.id
                                                && (spec.lang == want
                                                    || (spec.lang.is_latin() && want.is_latin()))
                                                && !matching.iter().any(|f| {
                                                    f.name.eq_ignore_ascii_case(spec.family)
                                                })
                                        })
                                    })
                                    .collect();
                            if !dl_offers.is_empty() {
                                menu = menu.child(
                                    div()
                                        .px(px(9.0))
                                        .pt(px(6.0))
                                        .pb(px(2.0))
                                        .text_size(gpui::rems(10.0 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rth.muted())
                                        .child("DOWNLOADABLE FONTS"),
                                );
                                for (di, dl_model) in dl_offers.into_iter().enumerate() {
                                    let spec = hanstat::models::FONT_DOWNLOADS
                                        .iter()
                                        .find(|s| s.model.id == dl_model.id);
                                    let label = spec.map(|s| s.label).unwrap_or(dl_model.title);
                                    let mb = dl_model.total_bytes() as f64 / 1_000_000.0;
                                    let is_dl =
                                        app.model_downloading.as_deref() == Some(dl_model.title);
                                    let item_hover = with_alpha(rth.accent(), 0.10);
                                    menu = menu.child(
                                        div()
                                            .id((
                                                SharedString::from(format!(
                                                    "rfont-dl-{}",
                                                    slot.id_suffix()
                                                )),
                                                di,
                                            ))
                                            .px(px(9.0))
                                            .py(px(5.0))
                                            .rounded(px(5.0))
                                            .cursor(CursorStyle::PointingHand)
                                            .hover(move |s| s.bg(item_hover))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.download_model_bg(dl_model, cx);
                                            }))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(gpui::rems(11.5 / 16.0))
                                                    .text_color(rth.text())
                                                    .child(label),
                                            )
                                            .child(
                                                div()
                                                    .text_size(gpui::rems(10.0 / 16.0))
                                                    .text_color(rth.accent())
                                                    .child(if is_dl {
                                                        "Downloading…".to_owned()
                                                    } else {
                                                        format!("↓ {mb:.1} MB")
                                                    }),
                                            ),
                                    );
                                }
                            }
                            row_wrap = row_wrap.child(menu);
                        }

                        font_section = font_section.child(row_wrap);
                    }

                    // Body weight selector — strictly exposes only real upright weights
                    // present in the currently selected body font.
                    let body_slot = active_body_slot(&app.reader_prefs);
                    let body_font_name = chosen_slot_font_name(
                        &app.reader_prefs,
                        &app.reader_fonts,
                        body_slot,
                        book_lang,
                    );
                    let body_fam = app
                        .reader_fonts
                        .iter()
                        .find(|f| f.name.eq_ignore_ascii_case(&body_font_name));
                    let real_weights: Vec<u16> = body_fam
                        .map(|f| f.available_weights().to_vec())
                        .unwrap_or_default();
                    let saved_weight = app.reader_prefs.body_weight_for(&body_font_name);
                    let default_weight = body_fam.map_or(400, |f| f.default_weight());
                    let effective_weight = body_fam
                        .map(|f| f.resolve_weight(saved_weight))
                        .unwrap_or_else(|| saved_weight.unwrap_or(400));

                    let weight_row = match real_weights.as_slice() {
                        [] => div()
                            .pt(px(2.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .w(app_th.sz(68.0))
                                    .flex_none()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.subtle())
                                    .child("Weight"),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .text_color(rth.muted())
                                    .child(if !app.reader_fonts_scanned {
                                        "Scanning fonts…"
                                    } else {
                                        "Default"
                                    }),
                            ),
                        [only] => {
                            let only = *only;
                            let tip_msg =
                                format!("{body_font_name} only has one upright weight ({only})");
                            div()
                                .pt(px(2.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(68.0))
                                        .flex_none()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .text_color(rth.subtle())
                                        .child("Weight"),
                                )
                                .child(
                                    div()
                                        .id("rfont-weight-single")
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(rth.muted())
                                        .tooltip(tip(tip_msg, app_th.dark))
                                        .child(format!(
                                            "{only} · {} (only weight)",
                                            weight_name(only)
                                        )),
                                )
                        }
                        weights => {
                            let mut pills = div().flex().flex_wrap().gap(px(4.0));
                            let pill_hover = with_alpha(rth.muted(), 0.16);
                            for &w in weights {
                                let active = effective_weight == w;
                                let fam_for_click = body_font_name.clone();
                                let tip_msg =
                                    format!("{w} · {} ({body_font_name})", weight_name(w));
                                pills = pills.child(
                                    div()
                                        .id(("rfont-weight-opt", w as usize))
                                        .h(app_th.sz(24.0))
                                        .px(app_th.sz(8.0))
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .bg(if active {
                                            with_alpha(rth.accent(), 0.22)
                                        } else {
                                            rth.desk()
                                        })
                                        .border_1()
                                        .border_color(if active {
                                            rth.accent()
                                        } else {
                                            rth.border()
                                        })
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active { rth.accent() } else { rth.text() })
                                        .cursor(CursorStyle::PointingHand)
                                        .when(!active, |d| d.hover(move |s| s.bg(pill_hover)))
                                        .tooltip(tip(tip_msg, app_th.dark))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_reader_body_weight(
                                                fam_for_click.clone(),
                                                Some(w),
                                                cx,
                                            );
                                        }))
                                        .child(w.to_string()),
                                );
                            }
                            let show_reset = saved_weight.is_some_and(|w| w != default_weight);
                            let fam_for_reset = body_font_name.clone();
                            div()
                                .pt(px(2.0))
                                .flex()
                                .flex_col()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(gpui::rems(12.0 / 16.0))
                                                .text_color(rth.subtle())
                                                .child("Weight"),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(gpui::rems(11.0 / 16.0))
                                                        .text_color(rth.muted())
                                                        .child(format!(
                                                            "{effective_weight} · {}",
                                                            weight_name(effective_weight)
                                                        )),
                                                )
                                                .when(show_reset, |d| {
                                                    d.child(
                                                div()
                                                    .id("rfont-weight-reset")
                                                    .px(app_th.sz(6.0))
                                                    .h(app_th.sz(20.0))
                                                    .rounded(px(5.0))
                                                    .bg(rth.desk())
                                                    .border_1()
                                                    .border_color(rth.border())
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(gpui::rems(10.5 / 16.0))
                                                    .text_color(rth.subtle())
                                                    .cursor(CursorStyle::PointingHand)
                                                    .hover(move |s| s.bg(pill_hover))
                                                    .tooltip(tip(
                                                        format!(
                                                            "Reset to default ({default_weight})"
                                                        ),
                                                        app_th.dark,
                                                    ))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.set_reader_body_weight(
                                                            fam_for_reset.clone(),
                                                            None,
                                                            cx,
                                                        );
                                                    }))
                                                    .child("Reset"),
                                            )
                                                }),
                                        ),
                                )
                                .child(pills)
                        }
                    };

                    font_section = font_section.child(weight_row);
                    font_section
                });
        }
        AaTab::Theme => {
            let open_bid = app.store.open_book.as_ref().map(|b| b.id.clone());
            let has_override = open_bid
                .as_deref()
                .and_then(|id| app.reader_prefs.book_overrides.get(id))
                .is_some_and(|ov| !ov.is_empty());
            panel = panel
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Follow app theme"),
                        )
                        .child(
                            toggle_switch(
                                "rtheme-follow-app",
                                app.reader_prefs.follow_app_theme,
                                app_th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_prefs.follow_app_theme =
                                    !this.reader_prefs.follow_app_theme;
                                this.save_reader_prefs();
                                this.notify_dict_popup(cx);
                                cx.notify();
                            })),
                        ),
                )
                .when_some(open_bid, |d, bid| {
                    let bid_save = bid.clone();
                    let bid_clear = bid;
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .p(px(8.0))
                            .rounded(px(8.0))
                            .bg(rth.desk())
                            .border_1()
                            .border_color(rth.border())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .text_color(rth.subtle())
                                    .child(if has_override {
                                        "Using custom display for this book"
                                    } else {
                                        "Per-book display override"
                                    }),
                            )
                            .child(if has_override {
                                r_step("rbook-ov-clear", "Reset")
                                    .h(app_th.sz(22.0))
                                    .px(app_th.sz(7.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.reader_prefs.book_overrides.remove(&bid_clear);
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }))
                            } else {
                                r_step("rbook-ov-save", "Save for book")
                                    .h(app_th.sz(22.0))
                                    .px(app_th.sz(7.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.reader_prefs.book_overrides.insert(
                                            bid_save.clone(),
                                            crate::reader_state::BookDisplayOverride {
                                                size: Some(this.reader_font_size),
                                                line_spacing: Some(this.reader_line_height),
                                                theme: Some(this.reader_theme_id.clone()),
                                                vertical: Some(
                                                    this.reader_layout
                                                        == ReaderLayoutMode::Vertical,
                                                ),
                                            },
                                        );
                                        this.save_reader_prefs();
                                        this.push_toast(
                                            "Saved display settings for this book only",
                                            cx,
                                        );
                                        cx.notify();
                                    }))
                            }),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child(format!(
                                    "READER THEME ({})",
                                    READER_THEMES.len() + app.custom_themes.len()
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(5.0))
                                .when(is_custom_active, |d| {
                                    let id_ed = active_custom_id.clone();
                                    d.child(
                                        r_step("rtheme-edit-custom", "Edit")
                                            .h(app_th.sz(22.0))
                                            .px(app_th.sz(7.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_custom_theme_editor(
                                                    Some(id_ed.clone()),
                                                    cx,
                                                );
                                            })),
                                    )
                                })
                                .child(
                                    r_step("rtheme-new-custom", "+ Custom")
                                        .h(app_th.sz(22.0))
                                        .px(app_th.sz(7.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_custom_theme_editor(None, cx);
                                        })),
                                ),
                        ),
                )
                .child(swatches);
        }
    }

    panel.with_animation("aa-pop", motion::snappy(reduce), |el, t| el.opacity(t))
}

fn render_tts_mini_bar(
    app: &YeduApp,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let playing = app.tts.is_playing();
    let spd = app.tts.config.playback_speed;
    let (s_idx, s_total, _) = app.tts.sentence_progress();
    let sleep_badge = app.tts.sleep_timer_badge();
    let hover = with_alpha(rth.muted(), 0.16);
    let btn = |id: &'static str, lbl: &str| {
        div()
            .id(id)
            .h(app_th.sz(26.0))
            .px(app_th.sz(8.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover))
            .text_size(gpui::rems(12.0 / 16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rth.text())
            .child(lbl.to_owned())
    };
    let count_pill = if s_total > 0 {
        format!("{}/{} · {spd:.2}×", s_idx + 1, s_total)
    } else {
        format!("{spd:.2}×")
    };
    div()
        .id("reader-tts-mini-bar")
        .occlude()
        .absolute()
        .bottom(app_th.sz(34.0))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(10.0))
                .bg(rth.bar())
                .border_1()
                .border_color(rth.border())
                .shadow(app_th.popover_shadow())
                .font_family(SharedString::from(FONT_UI))
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(
                    btn("rtts-mini-prev", "‹")
                        .tooltip(tip("Previous sentence", app_th.dark))
                        .on_click(cx.listener(|this, _, _, _| this.tts.step_sentence(-1))),
                )
                .child(
                    btn("rtts-mini-restart", "↻")
                        .tooltip(tip("Restart current sentence", app_th.dark))
                        .on_click(cx.listener(|this, _, _, _| this.tts.restart_sentence())),
                )
                .child(
                    btn("rtts-mini-toggle", if playing { "⏸" } else { "▶" })
                        .text_color(rth.accent())
                        .tooltip(tip(if playing { "Pause" } else { "Play" }, app_th.dark))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_reader_tts(cx))),
                )
                .child(
                    btn("rtts-mini-next", "›")
                        .tooltip(tip("Next sentence", app_th.dark))
                        .on_click(cx.listener(|this, _, _, _| this.tts.step_sentence(1))),
                )
                .child(
                    div()
                        .id("rtts-mini-meta")
                        .h(app_th.sz(24.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .bg(rth.page())
                        .border_1()
                        .border_color(rth.border())
                        .flex()
                        .items_center()
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(11.0 / 16.0))
                        .text_color(rth.muted())
                        .tooltip(tip("Open Read aloud controls", app_th.dark))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_tts_open = !this.reader_tts_open;
                            cx.notify();
                        }))
                        .child(count_pill),
                )
                .child(
                    div()
                        .id("rtts-mini-sleep")
                        .h(app_th.sz(24.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .bg(if sleep_badge.is_some() {
                            with_alpha(rth.accent(), 0.16)
                        } else {
                            rth.page()
                        })
                        .border_1()
                        .border_color(if sleep_badge.is_some() {
                            rth.accent()
                        } else {
                            rth.border()
                        })
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(11.0 / 16.0))
                        .text_color(if sleep_badge.is_some() {
                            rth.accent()
                        } else {
                            rth.muted()
                        })
                        .tooltip(tip("Sleep timer", app_th.dark))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_tts_open = true;
                            cx.notify();
                        }))
                        .child(
                            sleep_badge
                                .map(|b| format!("☾ {b}"))
                                .unwrap_or_else(|| "☾".to_owned()),
                        ),
                )
                .child(
                    btn("rtts-mini-stop", "■")
                        .text_color(rth.muted())
                        .tooltip(tip("Stop Read aloud", app_th.dark))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tts.stop();
                            this.reader_tts_playing = false;
                            cx.notify();
                        })),
                ),
        )
}

fn render_tts_popover(
    app: &YeduApp,
    window: &Window,
    linux_csd: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let active = app.tts.is_active();
    let playing = app.tts.is_playing();
    let src = app.tts.config.source;
    let prefer_native = app.tts.config.prefer_duchinese_audio;
    let spd = app.tts.config.playback_speed;
    let available_native_label: Option<&'static str> =
        app.store.open_book.as_ref().and_then(|open| {
            let ch_idx = open
                .current_chapter
                .min(open.chapters.len().saturating_sub(1));
            let ch = open.chapters.get(ch_idx)?;
            let ctx = crate::tts_engine::NativeAudioCtx {
                book_path: open.path.clone(),
                epub: open.epub.clone(),
                spine_idx: ch.spine_idx,
                spine_href: ch.spine_href.clone(),
            };
            crate::tts_engine::native_audio_label(&open.id, ch_idx, Some(&ctx))
        });
    let active_native_label: Option<String> = app.tts.active_source_label().or_else(|| {
        if prefer_native {
            available_native_label.map(str::to_owned)
        } else {
            None
        }
    });
    let using_native = active_native_label.is_some();
    let batch_snap = app
        .tts
        .batch
        .as_ref()
        .map(|b| (b.label.clone(), b.snapshot()));

    let r_btn = |id: &'static str, lbl: &str, primary: bool| {
        div()
            .id(id)
            .h(app_th.sz(28.0))
            .px(app_th.sz(10.0))
            .rounded(px(7.0))
            .bg(if primary { rth.accent() } else { rth.page() })
            .border_1()
            .border_color(if primary { rth.accent() } else { rth.border() })
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .text_size(gpui::rems(11.5 / 16.0))
            .whitespace_nowrap()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if primary {
                if rth.dark {
                    hex(0x11111b)
                } else {
                    hex(0xffffff)
                }
            } else {
                rth.text()
            })
            .child(lbl.to_owned())
    };

    let panel = div()
        .id("reader-tts-popover")
        .occlude()
        .absolute()
        .top(app_th.sz(52.0))
        .right(reader_popover_right(linux_csd, app_th, 136.0))
        .w(app_th.sz(340.0))
        .max_w_full()
        .p(px(16.0))
        .rounded(px(12.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .font_family(SharedString::from(FONT_UI))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

    if let Some(choices) = &app.tts_picker {
        let count = choices.iter().filter(|c| c.checked).count();
        let voice = match src {
            crate::tts_engine::TtsSource::Local => {
                format!("Qwen3 · {}", app.tts.config.active_local_voice_name())
            }
            crate::tts_engine::TtsSource::Azure => app.tts.config.active_azure_voice().to_owned(),
            crate::tts_engine::TtsSource::System => {
                if app.tts.config.system_voice.is_empty() {
                    "System TTS".to_owned()
                } else {
                    format!("System · {}", app.tts.config.system_voice)
                }
            }
        };
        let ent = cx.entity();
        let accent = rth.accent();
        let text = rth.text();
        let muted = rth.muted();
        let dark = app_th.dark;
        let hover = with_alpha(muted, 0.12);
        let list = gpui::uniform_list("tts-chapters", choices.len(), move |range, _, cx| {
            let app = ent.read(cx);
            let Some(chapters) = &app.tts_picker else {
                return Vec::new();
            };
            range
                .map(|i| {
                    let chapter = &chapters[i];
                    let checked = chapter.checked;
                    let ent = ent.clone();
                    div()
                        .id(("tts-choice", i))
                        .w_full()
                        .h(gpui::rems(32.0 / 16.0))
                        .px(px(6.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |app, cx| {
                                if let Some(c) = app.tts_picker.as_mut().and_then(|v| v.get_mut(i))
                                {
                                    c.checked = !c.checked;
                                    cx.notify();
                                }
                            });
                        })
                        .child(
                            div()
                                .flex_none()
                                .size(gpui::rems(15.0 / 16.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(if checked { accent } else { muted })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(checked, |d| {
                                    d.bg(with_alpha(accent, 0.16)).child(icon(
                                        Icon::Check,
                                        12.0,
                                        true,
                                        accent,
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .id(("tts-label", i))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(gpui::rems(13.0 / 16.0))
                                .text_color(text)
                                .tooltip(tip(chapter.label.clone(), dark))
                                .child(chapter.label.clone()),
                        )
                        .when_some(
                            app.chapter_audio
                                .get(chapter.range.start)
                                .and_then(Option::as_ref),
                            |d, a| d.child(chapter_audio_badge(i, a, accent, dark)),
                        )
                })
                .collect()
        })
        .track_scroll(app.nested_list_scroll("tts-chapters"))
        .flex_1()
        .min_h_0()
        .w_full();

        let mut actions = div().flex().gap(px(6.0));
        for (id, label, checked) in [("tts-all", "All", true), ("tts-none", "None", false)] {
            actions = actions.child(r_btn(id, label, false).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(choices) = &mut this.tts_picker {
                        for c in choices {
                            c.checked = checked;
                        }
                        cx.notify();
                    }
                },
            )));
        }
        return panel
            .w(app_th.sz(400.0))
            .h(app_th.sz(392.0))
            .max_h(gpui::relative(0.75))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(13.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text)
                                    .child("Pre-generate chapters"),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .text_color(accent)
                                    .truncate()
                                    .child(voice),
                            ),
                    )
                    .child(actions),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(r_btn("tts-back", "Back", false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.tts_picker = None;
                            cx.notify();
                        },
                    )))
                    .child(
                        r_btn(
                            "tts-generate",
                            &format!("Generate selected ({count})"),
                            true,
                        )
                        .flex_1()
                        .when(count == 0, |d| d.opacity(0.45).cursor(CursorStyle::Arrow))
                        .when(count > 0, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| this.pregenerate_selected(cx)))
                        }),
                    ),
            )
            .with_animation("tts-pop", motion::snappy(reduce), |el, t| el.opacity(t))
            .into_any_element();
    }

    let tts_close_hover = with_alpha(rth.muted(), 0.18);
    panel
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w_0()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child("READ ALOUD"),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.accent())
                                .child(if let Some(ref native_lbl) = active_native_label {
                                    native_lbl.clone()
                                } else if src == crate::tts_engine::TtsSource::Local {
                                    if let Some(ref did) = app.tts.config.local_designed {
                                        app.tts
                                            .config
                                            .saved_local_voices
                                            .iter()
                                            .find(|v| &v.id == did)
                                            .map(|v| v.name.clone())
                                            .unwrap_or_else(|| "Custom voice".to_owned())
                                    } else {
                                        format!("Qwen3 · {}", app.tts.config.local_speaker)
                                    }
                                } else if src == crate::tts_engine::TtsSource::System {
                                    if app.tts.config.system_voice.is_empty() {
                                        "System TTS".to_owned()
                                    } else {
                                        format!("System · {}", app.tts.config.system_voice)
                                    }
                                } else {
                                    app.tts.config.active_azure_voice().to_owned()
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .id("rtts-voice-settings")
                                .h(app_th.sz(24.0))
                                .px(app_th.sz(7.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.bg(tts_close_hover))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .text_color(rth.subtle())
                                .tooltip(tip("Open Read aloud voice settings", app_th.dark))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_reader_overlays();
                                    this.open_settings(SettingsPage::Audio, cx);
                                }))
                                .child(icon(Icon::Gear, 12.5, false, rth.subtle()))
                                .child("Voices…"),
                        )
                        .child(
                            div()
                                .id("rtts-close-x")
                                .w(app_th.sz(24.0))
                                .h(app_th.sz(24.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.bg(tts_close_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reader_tts_open = false;
                                    this.tts_picker = None;
                                    cx.notify();
                                }))
                                .child(icon(Icon::X, 13.0, false, rth.muted())),
                        ),
                ),
        )
        // Transport controls + Sentence X of Y preview
        .child({
            let (s_idx, s_total, s_text) = app.tts.sentence_progress();
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .when(active && s_total > 0, |col| {
                    col.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(7.0))
                            .bg(rth.page())
                            .border_1()
                            .border_color(rth.border())
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(10.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rth.accent())
                                    .child(format!("Sentence {} of {s_total}", s_idx + 1)),
                            )
                            .when(!s_text.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(rth.text())
                                        .truncate()
                                        .child(s_text),
                                )
                            }),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(r_btn("rtts-prev", "‹", false).on_click(cx.listener(
                            |this, _, _, _| {
                                this.tts.step_sentence(-1);
                            },
                        )))
                        .when(active, |d| {
                            d.child(
                                r_btn("rtts-restart", "↻", false)
                                    .tooltip(tip("Restart current sentence", app_th.dark))
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.tts.restart_sentence();
                                    })),
                            )
                        })
                        .child(
                            r_btn(
                                "rtts-play",
                                if playing {
                                    "⏸ Pause"
                                } else if active {
                                    "▶ Resume"
                                } else {
                                    "▶ Play"
                                },
                                true,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_reader_tts(cx);
                            })),
                        )
                        .child(r_btn("rtts-next", "›", false).on_click(cx.listener(
                            |this, _, _, _| {
                                this.tts.step_sentence(1);
                            },
                        )))
                        .when(active, |d| {
                            d.child(r_btn("rtts-stop", "Stop", false).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.tts.stop();
                                    this.reader_tts_playing = false;
                                    cx.notify();
                                },
                            )))
                        }),
                )
        })
        // Quick source switch (shows native DuChinese / Slow Chinese / 두루책방 / EPUB narration when available)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .when_some(available_native_label, |d, native_lbl| {
                    d.child(
                        r_btn("rtts-src-native", native_lbl, using_native)
                            .w_full()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.prefer_duchinese_audio = true;
                                this.tts.config.save();
                                if this.tts.is_active() {
                                    this.tts.stop();
                                    this.toggle_reader_tts(cx);
                                } else {
                                    cx.notify();
                                }
                            })),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            r_btn(
                                "rtts-src-az",
                                "Azure Neural",
                                !using_native && src == crate::tts_engine::TtsSource::Azure,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.prefer_duchinese_audio = false;
                                this.tts.config.source = crate::tts_engine::TtsSource::Azure;
                                this.tts.config.save();
                                if this.tts.is_active() {
                                    this.tts.stop();
                                    this.toggle_reader_tts(cx);
                                } else {
                                    cx.notify();
                                }
                            })),
                        )
                        .child(
                            r_btn(
                                "rtts-src-loc",
                                "Local Qwen3",
                                !using_native && src == crate::tts_engine::TtsSource::Local,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.prefer_duchinese_audio = false;
                                this.tts.config.source = crate::tts_engine::TtsSource::Local;
                                this.tts.config.save();
                                if this.tts.is_active() {
                                    this.tts.stop();
                                    this.toggle_reader_tts(cx);
                                } else {
                                    cx.notify();
                                }
                            })),
                        )
                        .child(
                            r_btn(
                                "rtts-src-sys",
                                "System",
                                !using_native && src == crate::tts_engine::TtsSource::System,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.prefer_duchinese_audio = false;
                                this.tts.config.source = crate::tts_engine::TtsSource::System;
                                this.tts.config.save();
                                if this.tts.is_active() {
                                    this.tts.stop();
                                    this.toggle_reader_tts(cx);
                                } else {
                                    cx.notify();
                                }
                            })),
                        ),
                )
                .when_some(active_native_label.clone(), |d, native_lbl| {
                    d.child(
                        div()
                            .text_size(gpui::rems(11.0 / 16.0))
                            .text_color(rth.muted())
                            .child(format!(
                                "Using built-in {native_lbl} instead of TTS for this chapter."
                            )),
                    )
                }),
        )
        // Speed control
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(rth.text())
                        .child(format!("Speed · {spd:.2}× (pitch-preserved)")),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(5.0))
                        .child(r_btn("rtts-spd-dn", "−", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                let s = ((this.tts.config.playback_speed - 0.1).max(0.5) * 10.0)
                                    .round()
                                    / 10.0;
                                this.tts.set_speed(s);
                                cx.notify();
                            },
                        )))
                        .child(r_btn("rtts-spd-up", "+", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                let s = ((this.tts.config.playback_speed + 0.1).min(2.0) * 10.0)
                                    .round()
                                    / 10.0;
                                this.tts.set_speed(s);
                                cx.notify();
                            },
                        ))),
                ),
        )
        // Sleep Timer (Off / 15 / 30 / 45 / 60 min / End of chapter / custom 1-180)
        .child({
            use hanstat_reading_core::audio::SleepTimerPreset;
            let st = app.tts.sleep_timer_state();
            let badge = app.tts.sleep_timer_badge();
            let presets = [
                ("Off", SleepTimerPreset::Off),
                ("15m", SleepTimerPreset::Minutes(15)),
                ("30m", SleepTimerPreset::Minutes(30)),
                ("45m", SleepTimerPreset::Minutes(45)),
                ("60m", SleepTimerPreset::Minutes(60)),
                ("End of ch.", SleepTimerPreset::EndOfChapter),
            ];
            let mut row = div().flex().flex_wrap().gap(px(5.0));
            for (i, (lbl, preset)) in presets.iter().enumerate() {
                let p_val = *preset;
                row = row.child(
                    r_btn(
                        match i {
                            0 => "rtts-st-0",
                            1 => "rtts-st-1",
                            2 => "rtts-st-2",
                            3 => "rtts-st-3",
                            4 => "rtts-st-4",
                            _ => "rtts-st-5",
                        },
                        lbl,
                        st.preset == p_val,
                    )
                    .h(app_th.sz(24.0))
                    .px(px(7.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tts.set_sleep_timer(p_val);
                        cx.notify();
                    })),
                );
            }
            div()
                .pt(px(8.0))
                .border_t_1()
                .border_color(rth.border())
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(10.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child("SLEEP TIMER"),
                        )
                        .when_some(badge, |d, b| {
                            d.child(
                                div()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rth.accent())
                                    .child(format!("☾ {b}")),
                            )
                        }),
                )
                .child(row)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(crate::components::text_input(
                                    &app.sleep_timer_custom_input,
                                    app_th,
                                    window,
                                    cx,
                                )),
                        )
                        .child(
                            r_btn("rtts-st-custom", "Set", false)
                                .h(app_th.sz(28.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.apply_custom_sleep_timer(cx);
                                })),
                        ),
                )
        })
        // Batch pre-generate + .hbook export + Audio Dashboard
        .child(
            div()
                .pt(px(8.0))
                .border_t_1()
                .border_color(rth.border())
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(10.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child("PRE-GENERATE & AUDIOBOOK"),
                        )
                        .child(
                            r_btn("rtts-dashboard", "Audio dashboard…", false)
                                .h(app_th.sz(22.0))
                                .px(px(7.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_book_audio_dashboard(cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(
                            r_btn("rtts-select", "Select chapters…", false)
                                .flex_1()
                                .when(batch_snap.as_ref().is_some_and(|(_, s)| !s.2), |d| {
                                    d.opacity(0.45).cursor(CursorStyle::Arrow)
                                })
                                .when(batch_snap.as_ref().is_none_or(|(_, s)| s.2), |d| {
                                    d.on_click(cx.listener(|this, _, _, cx| {
                                        this.pick_tts_chapters(cx);
                                    }))
                                }),
                        )
                        .child(r_btn("rtts-exp-hb", ".hbook…", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                let inc = this.hbook_export_include_book;
                                this.export_book_hbook(inc, cx);
                            },
                        )))
                        .child(
                            r_btn("rtts-exp-mp3", "Audiobook…", false).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.export_book_audiobook_mp3(cx);
                                },
                            )),
                        ),
                )
                .child(
                    div()
                        .id("rtts-hbook-inc-row")
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .cursor(CursorStyle::PointingHand)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.hbook_export_include_book = !this.hbook_export_include_book;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .size(px(14.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(if app.hbook_export_include_book {
                                    rth.accent()
                                } else {
                                    rth.muted()
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(app.hbook_export_include_book, |d| {
                                    d.bg(with_alpha(rth.accent(), 0.18)).child(icon(
                                        Icon::Check,
                                        10.0,
                                        true,
                                        rth.accent(),
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .text_color(rth.muted())
                                .child("Include book file in .hbook export"),
                        ),
                )
                .when_some(batch_snap, |d, (lbl, (done, total, finished, err))| {
                    d.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(7.0))
                            .bg(rth.page())
                            .border_1()
                            .border_color(rth.border())
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(if err.is_some() {
                                        app_th.red_ink
                                    } else {
                                        rth.text()
                                    })
                                    .truncate()
                                    .child(if let Some(e) = err {
                                        e
                                    } else if finished {
                                        format!("{lbl}: ready ({done}/{total} sentences)")
                                    } else if total == 0 {
                                        "Preparing selected chapters…".to_owned()
                                    } else {
                                        format!("Generating {lbl}: {done}/{total}…")
                                    }),
                            )
                            .when(!finished, |row| {
                                row.child(
                                    r_btn("rtts-batch-cancel", "Cancel", false)
                                        .h(app_th.sz(24.0))
                                        .px(app_th.sz(7.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.tts.cancel_batch();
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                }),
        )
        .with_animation("tts-pop", motion::snappy(reduce), |el, t| el.opacity(t))
        .into_any_element()
}

fn sentence_and_context_at(paragraph: &str, byte_idx: Option<usize>) -> (String, Option<String>) {
    let fallback = paragraph.trim_matches('　').trim().to_owned();
    let sents = crate::tts_engine::split_sentences(paragraph);
    if sents.is_empty() {
        return (fallback, None);
    }
    let Some(b) = byte_idx else {
        return (fallback, None);
    };
    let idx = sents
        .iter()
        .position(|(r, _)| r.start <= b && b < r.end)
        .or_else(|| sents.iter().rposition(|(r, _)| r.start <= b))
        .unwrap_or(0);
    let target = sents[idx].1.trim_matches('　').trim().to_owned();
    let target = if target.is_empty() { fallback } else { target };
    let context = if idx > 0 {
        let from = idx.saturating_sub(2);
        let joined: String = sents[from..idx]
            .iter()
            .map(|(_, s)| s.trim_matches('　').trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        (!joined.is_empty()).then_some(joined)
    } else {
        None
    };
    (target, context)
}

#[allow(clippy::too_many_arguments)]
fn render_reader_context_menu(
    menu: &ReaderContextMenu,
    open: &crate::store::OpenBook,
    ch_idx: usize,
    viewport: gpui::Size<Pixels>,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let mw = (224.0_f32 * app_th.ui_scale).round();
    let mh = (196.0_f32 * app_th.ui_scale).round();
    let min_top = (50.0_f32 * app_th.ui_scale).round();
    let vp_w = f32::from(viewport.width).max(mw + 24.0);
    let vp_h = f32::from(viewport.height).max(mh + 24.0);
    let left = f32::from(menu.position.x).clamp(12.0, (vp_w - mw - 12.0).max(12.0));
    let top = f32::from(menu.position.y).clamp(min_top, (vp_h - mh - 12.0).max(min_top));

    let text_copy = menu.text.clone();
    let text_tr = menu.text.clone();
    let ctx_tr = menu.context.clone();
    let anchor_tr = menu.position;
    let text_ps = menu.text.clone();
    let text_qt = menu.text.clone();
    let text_anki = menu.text.clone();
    let ctx_anki = menu.context.clone();
    let para_idx = menu.para_idx;
    let book_lang = open.lang;
    let book_id = open.id.clone();
    let book_title = open.title.clone();
    let ch_label = open
        .chapters
        .get(ch_idx)
        .map(|c| c.label.clone())
        .unwrap_or_default();

    let row = |id: &'static str, lbl: &'static str, ic: Icon| {
        div()
            .id(id)
            .w_full()
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(7.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(with_alpha(rth.accent(), 0.14)))
            .text_size(gpui::rems(12.5 / 16.0))
            .text_color(rth.text())
            .child(icon(ic, 14.0, false, rth.subtle()))
            .child(lbl)
    };

    div()
        .id("reader-ctx-menu")
        .occlude()
        .absolute()
        .top(px(top))
        .left(px(left))
        .w(px(mw))
        .p(px(6.0))
        .rounded(px(10.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .font_family(SharedString::from(FONT_UI))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            row("rctx-copy", "Copy text", Icon::Copy).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.reader_context_menu = None;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text_copy.clone()));
                    this.push_toast("Copied text to clipboard", cx);
                },
            )),
        )
        .child(
            row("rctx-tts", "Read aloud from here", Icon::Play).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.reader_context_menu = None;
                    this.start_reader_tts_from_para(para_idx, cx);
                },
            )),
        )
        .child(
            row("rctx-tr", "Translate passage", Icon::Lightbulb).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.reader_context_menu = None;
                    this.translate_reader_sentence(
                        text_tr.clone(),
                        ctx_tr.clone(),
                        book_lang,
                        Some(anchor_tr),
                        cx,
                    );
                },
            )),
        )
        .child(
            row("rctx-ps", "Save passage", Icon::BookBookmark).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.reader_context_menu = None;
                    let (start_off, end_off) = this
                        .store
                        .open_book
                        .as_ref()
                        .and_then(|b| b.chapters.get(ch_idx))
                        .map(|ch| {
                            let before_chars: usize = ch
                                .paragraphs
                                .iter()
                                .take(para_idx)
                                .map(|p| p.chars().count())
                                .sum();
                            let in_para = ch
                                .paragraphs
                                .get(para_idx)
                                .and_then(|p| {
                                    p.find(text_ps.as_str())
                                        .map(|byte_ix| p[..byte_ix].chars().count())
                                })
                                .unwrap_or(0);
                            let counted_start = before_chars + in_para;
                            let counted_end = counted_start + text_ps.chars().count();
                            let s = ch
                                .source_for_counted_offset(counted_start)
                                .unwrap_or(counted_start as u32);
                            let e = ch
                                .source_for_counted_offset(counted_end)
                                .unwrap_or(counted_end as u32)
                                .max(s);
                            (s, e)
                        })
                        .unwrap_or((0, 0));
                    this.bookmarks.add_passage_with_offsets(
                        &book_id,
                        ch_idx,
                        start_off,
                        end_off,
                        ch_label.clone(),
                        text_ps.clone(),
                    );
                    this.push_toast("Saved passage to Contents → Passages", cx);
                },
            )),
        )
        .child(
            row("rctx-anki", "Create Anki card", Icon::Cards).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.reader_context_menu = None;
                    this.create_anki_card_from_text(
                        text_anki.clone(),
                        ctx_anki.clone(),
                        String::new(),
                        Some(ch_idx),
                        Some(para_idx),
                        cx,
                    );
                },
            )),
        )
        .child(
            row("rctx-qt", "Export Quote Card…", Icon::Export).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.reader_context_menu = None;
                    let cl = this
                        .store
                        .open_book
                        .as_ref()
                        .and_then(|b| b.chapters.get(ch_idx))
                        .map(|c| c.label.clone())
                        .unwrap_or_default();
                    this.open_quote_modal(text_qt.clone(), book_title.clone(), cl, cx);
                },
            )),
        )
}

fn render_note_editor_modal(
    app: &YeduApp,
    ed: &crate::app::ReaderNoteEditor,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let input_el = app.reader_note_input.update(cx, |inp, cx| {
        inp.render_with_theme(app_th, window, cx).into_any_element()
    });
    div()
        .id("reader-note-editor-backdrop")
        .occlude()
        .absolute()
        .inset_0()
        .bg(with_alpha(gpui::black(), 0.45))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .w(px(440.0))
                .max_w(px(520.0))
                .p(px(18.0))
                .rounded(px(12.0))
                .bg(rth.bar())
                .border_1()
                .border_color(rth.border())
                .shadow(app_th.popover_shadow())
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(14.0 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rth.text())
                                        .child(if ed.is_bookmark {
                                            "Bookmark Private Note"
                                        } else {
                                            "Passage Private Note"
                                        }),
                                )
                                .when(!ed.chapter_label.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .text_color(rth.muted())
                                            .child(ed.chapter_label.clone()),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id("note-ed-close")
                                .cursor(CursorStyle::PointingHand)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reader_note_editor = None;
                                    cx.notify();
                                }))
                                .child(icon(Icon::X, 14.0, false, rth.muted())),
                        ),
                )
                .child(
                    div()
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(with_alpha(rth.page(), 0.65))
                        .border_1()
                        .border_color(rth.border())
                        .text_size(gpui::rems(12.0 / 16.0))
                        .line_height(gpui::rems(17.5 / 16.0))
                        .text_color(rth.subtle())
                        .child(ed.excerpt.clone()),
                )
                .child(input_el)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(8.0))
                        .child(
                            button(
                                "note-ed-cancel",
                                "Cancel",
                                None,
                                ButtonVariant::Ghost,
                                false,
                                app_th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_note_editor = None;
                                cx.notify();
                            })),
                        )
                        .child(
                            button(
                                "note-ed-save",
                                "Save note",
                                None,
                                ButtonVariant::Primary,
                                false,
                                app_th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_saved_item_note(cx);
                            })),
                        ),
                ),
        )
}

fn render_delete_confirm_modal(
    del: &crate::app::ReaderDeleteConfirm,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    div()
        .id("reader-del-confirm-backdrop")
        .occlude()
        .absolute()
        .inset_0()
        .bg(with_alpha(gpui::black(), 0.45))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .w(px(400.0))
                .p(px(18.0))
                .rounded(px(12.0))
                .bg(rth.bar())
                .border_1()
                .border_color(rth.border())
                .shadow(app_th.popover_shadow())
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(gpui::rems(14.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .child(if del.is_bookmark {
                            "Delete bookmark with note?"
                        } else {
                            "Delete saved passage with note?"
                        }),
                )
                .child(
                    div()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(rth.subtle())
                        .child("This item has a private note attached. Removing it will also delete the note:"),
                )
                .when(!del.excerpt.is_empty(), |d| {
                    d.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(7.0))
                            .bg(with_alpha(rth.page(), 0.55))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(rth.subtle())
                            .truncate()
                            .child(del.excerpt.clone()),
                    )
                })
                .child(
                    div()
                        .p(px(9.0))
                        .rounded(px(7.0))
                        .bg(with_alpha(rth.accent(), 0.10))
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(rth.text())
                        .child(del.note.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(8.0))
                        .child(
                            button(
                                "del-conf-cancel",
                                "Keep",
                                None,
                                ButtonVariant::Ghost,
                                false,
                                app_th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_delete_confirm = None;
                                cx.notify();
                            })),
                        )
                        .child(
                            button(
                                "del-conf-ok",
                                "Delete",
                                Some(Icon::Trash),
                                ButtonVariant::Danger,
                                false,
                                app_th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_delete_saved_item(cx);
                            })),
                        ),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_translation_card(
    app: &YeduApp,
    tr: &ReaderTranslation,
    open: &crate::store::OpenBook,
    viewport: gpui::Size<Pixels>,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let vp_w = f32::from(viewport.width).max(360.0);
    let vp_h = f32::from(viewport.height).max(280.0);
    let margin = 16.0_f32;
    let card_w = 430.0_f32.min((vp_w - margin * 2.0).max(280.0));
    let max_h = 300.0_f32.min((vp_h - 110.0).max(160.0));

    let min_top = (54.0_f32 * app_th.ui_scale).round();
    let (left, top) = if let Some(anchor) = tr.anchor {
        let ax = f32::from(anchor.x);
        let ay = f32::from(anchor.y);
        let l = (ax - card_w * 0.35).clamp(margin, (vp_w - card_w - margin).max(margin));
        let space_below = vp_h - ay - 46.0 * app_th.ui_scale;
        let t = if space_below >= 180.0 {
            (ay + 14.0).min((vp_h - 170.0).max(min_top))
        } else {
            (ay - max_h.min(220.0) - 14.0).max(min_top)
        };
        (l, t)
    } else {
        (
            ((vp_w - card_w) * 0.5).max(margin),
            (vp_h - max_h.min(230.0) - 52.0 * app_th.ui_scale).max(min_top),
        )
    };

    let pop_fs = app
        .dict_engine
        .config
        .font_size
        .unwrap_or(13.5)
        .clamp(11.0, 22.0);
    let body_lh = (pop_fs * 1.50).round();

    let (badge_bg, badge_fg) = if tr.is_error {
        (app_th.red, app_th.red_ink)
    } else if tr.needs_download.is_some() {
        (app_th.peach, app_th.peach_ink)
    } else {
        (app_th.teal, app_th.teal_ink)
    };
    let badge_lbl = if tr.loading && !tr.translated.is_empty() {
        format!("{} · Translating…", tr.status)
    } else {
        tr.status.clone()
    };

    let can_copy = !tr.translated.trim().is_empty() && !tr.is_error && tr.needs_download.is_none();
    let copy_text = tr.translated.clone();

    let mut header_actions = div().flex().items_center().gap(px(4.0));
    if can_copy {
        header_actions = header_actions.child(
            div()
                .id("tr-copy-btn")
                .w(app_th.sz(26.0))
                .h(app_th.sz(26.0))
                .rounded(px(6.0))
                .bg(with_alpha(rth.muted(), 0.14))
                .flex()
                .items_center()
                .justify_center()
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(with_alpha(rth.muted(), 0.24)))
                .tooltip(tip("Copy translation", rth.dark))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_text.clone()));
                    this.push_toast("Copied translation to clipboard", cx);
                }))
                .child(icon(Icon::Copy, 13.0, false, rth.subtle())),
        );
    }
    header_actions = header_actions.child(
        div()
            .id("tr-close-btn")
            .w(app_th.sz(26.0))
            .h(app_th.sz(26.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(with_alpha(rth.muted(), 0.20)))
            .tooltip(tip("Close translation (Esc)", rth.dark))
            .on_click(cx.listener(|this, _, _, cx| {
                this.dismiss_reader_translation();
                cx.notify();
            }))
            .child(icon(Icon::X, 13.0, false, rth.subtle())),
    );

    let mut content = div()
        .id("tr-card-scroll")
        .w_full()
        .min_w_0()
        .max_h(px((max_h - 56.0).max(96.0)))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .w_full()
                .pl(px(9.0))
                .border_l_2()
                .border_color(with_alpha(rth.accent(), 0.55))
                .text_size(px((pop_fs - 1.0).max(11.0)))
                .line_height(px((pop_fs * 1.42).round()))
                .text_color(rth.subtle())
                .child(tr.source.clone()),
        );

    if let Some(dl_bytes) = tr.needs_download {
        let mb = (dl_bytes as f64 / (1024.0 * 1024.0)).round() as u64;
        content = content
            .child(
                div()
                    .text_size(px(pop_fs))
                    .line_height(px(body_lh))
                    .text_color(rth.text())
                    .child(format!(
                        "Local translation model isn't downloaded yet (~{mb} MB). Download once for offline, private sentence translations."
                    )),
            )
            .child(
                div().flex().items_center().gap(px(8.0)).child(
                    button(
                        "tr-download-now",
                        "Download & Translate",
                        Some(Icon::Download),
                        ButtonVariant::Primary,
                        false,
                        app_th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.download_and_translate_reader(cx);
                    })),
                ),
            );
    } else {
        let display_text = if tr.translated.is_empty() && tr.loading {
            "Loading local translation model…".to_owned()
        } else {
            tr.translated.clone()
        };
        content = content.child(
            div()
                .w_full()
                .text_size(px(pop_fs))
                .line_height(px(body_lh))
                .text_color(if tr.is_error {
                    app_th.red_ink
                } else if tr.translated.is_empty() && tr.loading {
                    rth.muted()
                } else {
                    rth.text()
                })
                .child(display_text),
        );
    }

    div()
        .id("reader-translation-card")
        .occlude()
        .absolute()
        .top(px(top))
        .left(px(left))
        .w(px(card_w))
        .max_h(px(max_h))
        .p(px(14.0))
        .rounded(px(12.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .font_family(SharedString::from(FONT_UI))
        .map(|mut el| {
            el.style().text.get_or_insert_default().font_fallbacks =
                Some(crate::icons::cjk_fallbacks(open.lang));
            el
        })
        .flex()
        .flex_col()
        .gap(px(10.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(pill_badge(badge_lbl, badge_bg, badge_fg, rth.dark))
                .child(header_actions),
        )
        .child(content)
}

/// One flattened virtualized row inside a dictionary popup (`gpui::list`).
#[derive(Clone)]
enum PopupRow {
    GroupHeader {
        gi: usize,
    },
    UnlistedBox {
        gi: usize,
    },
    DictHeader {
        gi: usize,
        ei: usize,
        is_collapsed: bool,
    },
    GlossLine {
        gi: usize,
        ei: usize,
        li: usize,
        is_summary: bool,
        open_now: bool,
        fold_key: Option<String>,
    },
    ShowMoreLines {
        gi: usize,
        ei: usize,
        expand_key: String,
        hidden_remaining: usize,
    },
    ShowMoreGroups {
        more: usize,
    },
}

struct PopupListCache {
    lookup_rev: u64,
    layout_rev: u64,
    rows: Arc<Vec<PopupRow>>,
    list_state: gpui::ListState,
    /// Scrolls the rows when they are too few for the list.
    scroll: gpui::ScrollHandle,
}

/// Rows from which on the popup is a virtual list.
const POPUP_LIST_ROWS: usize = 15;

/// Zero-overhead `StyledText` wrapper that registers its exact painted `Bounds<Pixels>`
/// into `ReaderModifierLookupTargets` during `prepaint` — eliminating per-line
/// `gpui::canvas` elements, per-line hitboxes, and per-line mouse closures.
struct GlossTextElement {
    styled: StyledText,
    targets: ReaderModifierLookupTargets,
    level: usize,
    text: String,
    track_hover: bool,
    /// Yomitan `?query=` cross-references: byte range in the line → the
    /// word a click looks up in a child popup (as on Android).
    links: Vec<(Range<usize>, String)>,
    dict_idx: Option<usize>,
    is_example: bool,
    app_ent: gpui::Entity<YeduApp>,
    /// What it is in the popup, for selecting.
    row: usize,
    part: usize,
    shown: SharedString,
    action: bool,
    joined: Option<(usize, usize)>,
    selected: Option<Range<usize>>,
    selected_color: Hsla,
}

impl GlossTextElement {
    fn highlights(mut self, ranges: Vec<(Range<usize>, HighlightStyle)>) -> Self {
        self.styled = StyledText::new(self.shown.clone()).with_highlights(ranges);
        self
    }

    /// Words in it can be looked up, and `links` are.
    fn lookup(
        mut self,
        dict_idx: usize,
        links: Vec<(Range<usize>, String)>,
        is_example: bool,
        hover: bool,
    ) -> Self {
        self.track_hover = hover;
        if hover {
            self.text = self.shown.to_string();
        }
        self.dict_idx = Some(dict_idx);
        self.links = links;
        self.is_example = is_example;
        self
    }

    /// It is a piece of the text in the parts `first` to `last`.
    fn joined(mut self, first: usize, last: usize) -> Self {
        self.joined = Some((first, last));
        self
    }

    /// A click on it does something.
    fn action(mut self) -> Self {
        self.action = true;
        self
    }

    /// The lines of the selected range.
    fn selected_bounds(&self, bounds: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
        let layout = self.styled.layout();
        let Some((a, b)) = self.selected.as_ref().and_then(|r| {
            Some((
                layout.position_for_index(r.start)?,
                layout.position_for_index(r.end)?,
            ))
        }) else {
            return Vec::new();
        };
        let lh = layout.line_height();
        let line = |x0: Pixels, x1: Pixels, y: Pixels| {
            Bounds::from_corners(point(x0, y), point(x1, y + lh))
        };
        if a.y == b.y {
            return vec![line(a.x, b.x, a.y)];
        }
        let mut out = vec![line(a.x, bounds.right(), a.y)];
        let mut y = a.y + lh;
        while y + lh / 2.0 < b.y {
            out.push(line(bounds.left(), bounds.right(), y));
            y += lh;
        }
        out.push(line(bounds.left(), b.x, b.y));
        out
    }
}

impl IntoElement for GlossTextElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for GlossTextElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.styled.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        req: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled
            .prepaint(id, inspector_id, bounds, req, window, cx);
        if self.track_hover {
            self.targets.register_popup_gloss(
                bounds,
                self.level,
                self.text.clone(),
                self.styled.layout().clone(),
                self.links.clone(),
                self.dict_idx,
                self.is_example,
            );
        }
        self.targets.popup_text.borrow_mut().push(PopupTextTarget {
            bounds,
            level: self.level,
            row: self.row,
            part: self.part,
            text: self.shown.clone(),
            layout: self.styled.layout().clone(),
            action: self.action,
            joined: self.joined,
        });
        (!self.links.is_empty()).then(|| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        req: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for line in self.selected_bounds(bounds) {
            window.paint_quad(gpui::fill(line, self.selected_color));
        }
        self.styled
            .paint(id, inspector_id, bounds, req, &mut (), window, cx);
        let Some(hitbox) = prepaint.take() else {
            return;
        };
        let layout = self.styled.layout().clone();
        let link_at = {
            let links = self.links.clone();
            move |layout: &gpui::TextLayout, pos: gpui::Point<Pixels>| {
                let ix = layout.index_for_position(pos).ok()?;
                links
                    .iter()
                    .find(|(r, _)| r.contains(&ix))
                    .map(|(_, q)| q.clone())
            }
        };
        if hitbox.is_hovered(window) && link_at(&layout, window.mouse_position()).is_some() {
            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
        }
        let app_ent = self.app_ent.clone();
        let level = self.level;
        let dict_idx = self.dict_idx;
        // On release: a drag from a link selects text.
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
            if !phase.bubble() || ev.button != gpui::MouseButton::Left || !hitbox.is_hovered(window)
            {
                return;
            }
            if let Some(query) = link_at(&layout, ev.position) {
                app_ent.update(cx, |app, cx| {
                    let pressed = app
                        .popup_pressed(level)
                        .and_then(|pos| link_at(&layout, pos));
                    if pressed.as_ref() != Some(&query) || app.popup_has_selection() {
                        return;
                    }
                    app.open_child_popup(level, &query, 0, dict_idx, true, false, ev.position, cx);
                });
            }
        });
    }
}

/// Clears `popup_gloss` targets for `level` right before `child` (`gpui::list` or scroll div)
/// prepaints its visible rows, keeping Shift-hover hit-testing exact even on pure scroll frames.
struct PopupBodyTargetReset {
    targets: ReaderModifierLookupTargets,
    level: usize,
    fill_height: bool,
    child: AnyElement,
}

impl IntoElement for PopupBodyTargetReset {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for PopupBodyTargetReset {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let child_id = self.child.request_layout(window, cx);
        let mut style = Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            display: gpui::Display::Flex,
            flex_direction: gpui::FlexDirection::Column,
            ..Style::default()
        };
        style.size.width = gpui::relative(1.0).into();
        if self.fill_height {
            style.size.height = gpui::relative(1.0).into();
        }
        style.min_size.width = px(0.0).into();
        style.min_size.height = px(0.0).into();
        (window.request_layout(style, [child_id], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.targets.clear_popup_gloss_level(self.level);
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

fn build_popup_rows(app: &YeduApp, level: usize, lookup: &ActiveLookup) -> Vec<PopupRow> {
    const INITIAL_LINES_PER_ENTRY: usize = 20;
    let visible_group_limit = if level == 0 && app.popup_show_all_groups {
        lookup.groups.len()
    } else {
        lookup.groups.len().min(3)
    };
    let mut rows = Vec::with_capacity(64);
    for (gi, g) in lookup.groups.iter().take(visible_group_limit).enumerate() {
        rows.push(PopupRow::GroupHeader { gi });
        if g.unlisted {
            rows.push(PopupRow::UnlistedBox { gi });
        }
        for (ei, entry) in g.entries.iter().enumerate() {
            if entry.kanji && !app.dict_engine.config.show_kanji {
                continue;
            }
            let is_collapsed = app
                .popup_collapsed_overrides
                .get(&entry.dict_title)
                .copied()
                .unwrap_or(entry.collapsed);
            rows.push(PopupRow::DictHeader {
                gi,
                ei,
                is_collapsed,
            });
            if is_collapsed {
                continue;
            }
            let fold_prefix = format!("{level}/{gi}/{ei}");
            let summary_defaults: std::collections::HashMap<u32, bool> = entry
                .lines
                .iter()
                .filter(|l| l.summary != 0)
                .map(|l| (l.summary, l.open))
                .collect();
            let is_fold_open = |fold_id: u32| -> bool {
                let key = format!("{fold_prefix}/{fold_id}");
                if let Some(&v) = app.popup_open_folds.get(&key) {
                    return v;
                }
                summary_defaults.get(&fold_id).copied().unwrap_or(true)
            };
            let expand_key = format!("more/{level}/{gi}/{ei}");
            let show_all_lines = app
                .popup_open_folds
                .get(&expand_key)
                .copied()
                .unwrap_or(false);
            let mut visible_emitted = 0usize;
            let mut hidden_remaining = 0usize;
            for (li, line) in entry.lines.iter().enumerate() {
                if !line.folds.iter().all(|&f| is_fold_open(f)) {
                    continue;
                }
                if !show_all_lines && visible_emitted >= INITIAL_LINES_PER_ENTRY {
                    hidden_remaining += 1;
                    continue;
                }
                // Skip completely empty lines so virtualized list doesn't emit blank rows.
                let is_summary = line.summary != 0;
                if !is_summary && line.spans.iter().all(|s| s.text.trim().is_empty()) {
                    continue;
                }
                visible_emitted += 1;
                let open_now = if is_summary {
                    is_fold_open(line.summary)
                } else {
                    false
                };
                let fold_key = is_summary.then(|| format!("{fold_prefix}/{}", line.summary));
                rows.push(PopupRow::GlossLine {
                    gi,
                    ei,
                    li,
                    is_summary,
                    open_now,
                    fold_key,
                });
            }
            if hidden_remaining > 0 {
                rows.push(PopupRow::ShowMoreLines {
                    gi,
                    ei,
                    expand_key,
                    hidden_remaining,
                });
            }
        }
    }
    if level == 0 && lookup.groups.len() > visible_group_limit {
        rows.push(PopupRow::ShowMoreGroups {
            more: lookup.groups.len() - visible_group_limit,
        });
    }
    rows
}

/// Isolated GPUI view entity for the Reader's popup dictionary stack (root + up to 2 nested child
/// popups). Uses virtualized `gpui::list` per popup level so only visible lines are shaped/painted.
pub struct DictPopupOverlay {
    parent: gpui::WeakEntity<YeduApp>,
    list_caches: [Option<PopupListCache>; 3],
}

impl DictPopupOverlay {
    pub fn new(parent: gpui::WeakEntity<YeduApp>) -> Self {
        Self {
            parent,
            list_caches: [None, None, None],
        }
    }

    /// Where the rows of popup `level` are on the screen.
    pub fn body_bounds(&self, level: usize) -> Option<Bounds<Pixels>> {
        let c = self.list_caches.get(level)?.as_ref()?;
        Some(if c.rows.len() < POPUP_LIST_ROWS {
            c.scroll.bounds()
        } else {
            c.list_state.viewport_bounds()
        })
    }

    /// Scrolls popup `level` one step when `y` is past its rows, faster the further it is.
    pub fn scroll_towards(&mut self, level: usize, y: Pixels, cx: &mut Context<Self>) -> bool {
        let (Some(body), Some(Some(c))) = (self.body_bounds(level), self.list_caches.get(level))
        else {
            return false;
        };
        let past = if y < body.top() {
            y - body.top()
        } else if y > body.bottom() {
            y - body.bottom()
        } else {
            return false;
        };
        let step = past.clamp(px(-60.0), px(60.0)) * 0.4;
        if c.rows.len() < POPUP_LIST_ROWS {
            let mut offset = c.scroll.offset();
            offset.y = (offset.y - step).clamp(-c.scroll.max_offset().height, px(0.0));
            c.scroll.set_offset(offset);
        } else {
            c.list_state.scroll_by(step);
        }
        cx.notify();
        true
    }

    fn sync_level_cache(
        &mut self,
        app: &YeduApp,
        level: usize,
        lookup: &ActiveLookup,
    ) -> (Arc<Vec<PopupRow>>, gpui::ListState, gpui::ScrollHandle) {
        let lrev = app.popup_lookup_rev[level];
        let vrev = app.popup_layout_rev[level];
        match &mut self.list_caches[level] {
            Some(c) if c.lookup_rev == lrev && c.layout_rev == vrev => {
                (Arc::clone(&c.rows), c.list_state.clone(), c.scroll.clone())
            }
            Some(c) if c.lookup_rev == lrev => {
                let new_rows = Arc::new(build_popup_rows(app, level, lookup));
                let old_len = c.rows.len();
                c.list_state.splice(0..old_len, new_rows.len());
                c.rows = Arc::clone(&new_rows);
                c.layout_rev = vrev;
                (new_rows, c.list_state.clone(), c.scroll.clone())
            }
            slot => {
                let rows = Arc::new(build_popup_rows(app, level, lookup));
                let list_state =
                    gpui::ListState::new(rows.len(), gpui::ListAlignment::Top, px(96.0));
                let scroll = gpui::ScrollHandle::new();
                *slot = Some(PopupListCache {
                    lookup_rev: lrev,
                    layout_rev: vrev,
                    rows: Arc::clone(&rows),
                    list_state: list_state.clone(),
                    scroll: scroll.clone(),
                });
                (rows, list_state, scroll)
            }
        }
    }
}

impl gpui::Render for DictPopupOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_ent) = self.parent.upgrade() else {
            return div().into_any_element();
        };
        let app = app_ent.read(cx);
        let (Some(lookup), Some(source)) = (app.active_lookup.as_ref(), app.popup_source()) else {
            app.reader_hover_targets.clear_popup_gloss();
            self.list_caches = [None, None, None];
            return div().into_any_element();
        };
        // Clear any stale levels that are no longer open.
        for (lv, slot) in self
            .list_caches
            .iter_mut()
            .enumerate()
            .skip(1 + app.popup_children.len())
        {
            app.reader_hover_targets.clear_popup_gloss_level(lv);
            *slot = None;
        }
        let rth = resolve_reader_theme(&app.reader_theme_id, &app.custom_themes);
        let app_th = YeduTheme::for_reader_theme(&rth, app.store.settings.text_scale());
        let vp = window.viewport_size();

        let (root_rows, root_list, root_scroll) = self.sync_level_cache(app, 0, lookup);
        let mut child_synced = Vec::with_capacity(app.popup_children.len());
        for (ci, child_lookup) in app.popup_children.iter().enumerate() {
            let lv = ci + 1;
            if lv < 3 {
                let (r, ls, sc) = self.sync_level_cache(app, lv, child_lookup);
                child_synced.push((lv, r, ls, sc));
            }
        }

        let mut layer = div()
            .absolute()
            .top_0()
            .left_0()
            .w(px(0.0))
            .h(px(0.0))
            // The popup keeps the pointer from everything behind it, and a
            // drag goes on outside of it.
            .child({
                let app = app_ent.clone();
                let top_clear = popup_top_clear(app_th.ui_scale);
                gpui::canvas(
                    |_, _, _| (),
                    move |_, _, window: &mut Window, _| {
                        let moving = app.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                            let viewport = window.viewport_size();
                            if phase == gpui::DispatchPhase::Capture
                                && moving.update(cx, |this, cx| {
                                    this.drag_popup_size(ev, viewport, top_clear, cx)
                                        || this.drag_popup_selection(ev, cx)
                                })
                            {
                                cx.stop_propagation();
                            }
                        });
                        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                            if phase == gpui::DispatchPhase::Capture
                                && ev.button == MouseButton::Left
                            {
                                app.update(cx, |this, cx| {
                                    this.end_popup_drag(cx);
                                    this.end_popup_selection();
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_0()
            })
            .child(render_lookup_popup(
                app,
                &app_ent,
                0,
                lookup,
                &source,
                root_rows,
                root_list,
                root_scroll,
                vp,
                &rth,
                &app_th,
            ));

        for (lv, rows, list_state, scroll) in child_synced {
            if let Some(child_lookup) = app.popup_children.get(lv - 1) {
                layer = layer.child(render_lookup_popup(
                    app,
                    &app_ent,
                    lv,
                    child_lookup,
                    &source,
                    rows,
                    list_state,
                    scroll,
                    vp,
                    &rth,
                    &app_th,
                ));
            }
        }

        if let Some((level, at)) = app.popup_select.menu {
            layer = layer.child(render_popup_menu(
                app, &app_ent, level, at, vp, &rth, &app_th,
            ));
        }
        layer.into_any_element()
    }
}

#[derive(Clone)]
struct PopupRenderCtx {
    app_ent: gpui::Entity<YeduApp>,
    level: usize,
    lang: Lang,
    book_title: String,
    para_excerpt: String,
    source_chapter_idx: Option<usize>,
    source_para_idx: Option<usize>,
    source_byte_start: Option<usize>,
    installed_freq_titles: Vec<String>,
    pop_fs: f32,
    head_fs: f32,
    read_fs: f32,
    body_lh: f32,
    rth: ReaderTheme,
    app_th: YeduTheme,
    popup_font: SharedString,
    hover_targets: ReaderModifierLookupTargets,
    selected: Option<(PopupTextPos, PopupTextPos)>,
    /// Gathers the texts of the rows, for copying.
    pieces: Option<Rc<RefCell<Vec<PopupPiece>>>>,
}

impl PopupRenderCtx {
    /// Text number `part` of row `row`. In a copy, `before` stands between it and the text before.
    fn text(
        &self,
        row: usize,
        part: usize,
        before: &'static str,
        text: impl Into<SharedString>,
    ) -> GlossTextElement {
        self.piece(row, part, before, 0, text)
    }

    /// [`Self::text`] whose first `skip` bytes are never copied.
    fn piece(
        &self,
        row: usize,
        part: usize,
        before: &'static str,
        skip: usize,
        text: impl Into<SharedString>,
    ) -> GlossTextElement {
        let text = text.into();
        if let Some(pieces) = &self.pieces {
            pieces.borrow_mut().push(PopupPiece {
                row,
                part,
                before,
                skip,
                text: text.clone(),
            });
        }
        GlossTextElement {
            styled: StyledText::new(text.clone()),
            targets: self.hover_targets.clone(),
            level: self.level,
            text: String::new(),
            track_hover: false,
            links: Vec::new(),
            dict_idx: None,
            is_example: false,
            app_ent: self.app_ent.clone(),
            row,
            part,
            action: false,
            joined: None,
            selected: self
                .selected
                .and_then(|(start, end)| selected_bytes(row, part, text.len(), start, end)),
            selected_color: with_alpha(self.rth.accent(), 0.30),
            shown: text,
        }
    }
}

/// The text of popup `level` from `start` to `end`.
pub fn popup_text_between(
    app: &YeduApp,
    app_ent: &gpui::Entity<YeduApp>,
    level: usize,
    start: PopupTextPos,
    end: PopupTextPos,
) -> String {
    let lookup = if level == 0 {
        app.active_lookup.as_ref()
    } else {
        app.popup_children.get(level - 1)
    };
    let (Some(lookup), Some(source)) = (lookup, app.popup_source()) else {
        return String::new();
    };
    let rth = resolve_reader_theme(&app.reader_theme_id, &app.custom_themes);
    let app_th = YeduTheme::for_reader_theme(&rth, app.store.settings.text_scale());
    let mut pctx = popup_render_ctx(app, app_ent, level, lookup, &source, &rth, &app_th);
    let pieces = Rc::new(RefCell::new(Vec::new()));
    pctx.pieces = Some(Rc::clone(&pieces));
    for (ix, row) in build_popup_rows(app, level, lookup).iter().enumerate() {
        if (start.row..=end.row).contains(&ix) {
            render_popup_row(app, lookup, ix, row, &pctx);
        }
    }
    copied_text(pieces.take(), start, end)
}

/// Copy and Select all, on a right click in the popup.
fn render_popup_menu(
    app: &YeduApp,
    app_ent: &gpui::Entity<YeduApp>,
    level: usize,
    at: gpui::Point<Pixels>,
    viewport: gpui::Size<Pixels>,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> impl IntoElement {
    let (w, h) = (150.0, 80.0);
    let row = |id: &'static str, label: &'static str, ic: Icon| {
        div()
            .id(id)
            .w_full()
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(7.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(with_alpha(rth.accent(), 0.14)))
            .text_size(gpui::rems(12.5 / 16.0))
            .text_color(rth.text())
            .child(icon(ic, 14.0, false, rth.subtle()))
            .child(label)
    };
    let (copy, all) = (app_ent.clone(), app_ent.clone());
    div()
        .id("popup-text-menu")
        .occlude()
        .absolute()
        .left(at.x.min(viewport.width - px(w + 8.0)).max(px(8.0)))
        .top(at.y.min(viewport.height - px(h + 8.0)).max(px(8.0)))
        .w(px(w))
        .p(px(6.0))
        .rounded(px(10.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .font_family(SharedString::from(FONT_UI))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .when(app.popup_selected(level).is_some(), |d| {
            d.child(
                row("popup-copy", "Copy", Icon::Copy).on_click(move |_, _, cx| {
                    copy.update(cx, |this, cx| this.copy_popup_selection(cx));
                }),
            )
        })
        .child(
            row("popup-select-all", "Select all", Icon::Check).on_click(move |_, _, cx| {
                all.update(cx, |this, cx| this.select_all_popup_text(Some(level), cx));
            }),
        )
}

fn resolve_tone_color(tone: u8, cfg: &crate::dict_popup::PopupConfig, app_th: &YeduTheme) -> Hsla {
    if let Some(custom) = cfg.custom_tone_colors
        && (1..=4).contains(&tone)
    {
        let [r, g, b] = custom[(tone - 1) as usize];
        return hex(((r as u32) << 16) | ((g as u32) << 8) | (b as u32));
    }
    app_th.tone_color(tone)
}

fn resolve_pitch_color(
    accent: hanstat_reading_core::ja::Accent,
    cfg: &crate::dict_popup::PopupConfig,
    app_th: &YeduTheme,
) -> Hsla {
    use hanstat_reading_core::ja::Accent;
    if let Some(custom) = cfg.custom_pitch_colors {
        let i = match accent {
            Accent::Heiban => 0,
            Accent::Atamadaka => 1,
            Accent::Nakadaka => 2,
            Accent::Odaka => 3,
        };
        let [r, g, b] = custom[i];
        return hex(((r as u32) << 16) | ((g as u32) << 8) | (b as u32));
    }
    app_th.pitch_color(accent)
}

fn resolve_gender_color(
    gender: hanstat::dict::lookup::GrammaticalGender,
    cfg: &crate::dict_popup::PopupConfig,
    app_th: &YeduTheme,
) -> Hsla {
    use hanstat::dict::lookup::GrammaticalGender;
    if let Some(custom) = cfg.custom_gender_colors {
        let i = match gender {
            GrammaticalGender::Masculine | GrammaticalGender::MasculineFeminine => 0,
            GrammaticalGender::Feminine => 1,
            GrammaticalGender::Neuter => 2,
        };
        let [r, g, b] = custom[i];
        return hex(((r as u32) << 16) | ((g as u32) << 8) | (b as u32));
    }
    match gender {
        GrammaticalGender::Masculine => app_th.blue,
        GrammaticalGender::Feminine => app_th.red,
        GrammaticalGender::Neuter => app_th.green,
        GrammaticalGender::MasculineFeminine => app_th.mauve,
    }
}

fn render_popup_row(
    app: &YeduApp,
    lookup: &ActiveLookup,
    ix: usize,
    row: &PopupRow,
    pctx: &PopupRenderCtx,
) -> AnyElement {
    let rth = &pctx.rth;
    let app_th = &pctx.app_th;
    let level = pctx.level;
    let id_base = level * 100_000;

    match row {
        PopupRow::GroupHeader { gi } => {
            let Some(g) = lookup.groups.get(*gi) else {
                return div().into_any_element();
            };
            let gi = *gi;
            let level_lists = app.store.known.level_lists();
            let lang_for_word = pctx.lang;
            let lib_counts = app.lib_word_counts[lang_for_word].as_ref();
            let book_counts = app.book_word_counts.as_ref();

            let known_word = app.known_word_of(g).to_owned();
            let known_state = app.word_known_state(&known_word, lang_for_word);
            let anki_raw_status = app.word_anki_status(&g.book_word, lang_for_word);
            let word_for_known = known_word.clone();
            let word_for_unknown = known_word;
            // A name is forced as written (a Japanese key may be another word's).
            let word_for_name = g.written.clone();
            let is_name_active = app.is_word_name(&word_for_name, lang_for_word);
            let pop_cfg = &app.dict_engine.config;
            let configured = pop_cfg.anki.profile(lang_for_word).configured();

            let mut reading_row = div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap(px(4.0))
                .text_size(px(pctx.read_fs))
                .font_weight(FontWeight::SEMIBOLD);

            // Tone colours are for pinyin; a Japanese reading is plain kana,
            // with its pitch accent when a pitch dictionary has the word.
            let tones_apply = !lang_for_word.is_ja();
            let pitch_reading: String = if lang_for_word.is_ja() && !g.pitch.is_empty() {
                let r: String = g.reading_tones.iter().map(|(s, _)| s.as_str()).collect();
                if r.is_empty() { g.headword.clone() } else { r }
            } else {
                String::new()
            };
            let morae = hanstat_reading_core::ja::morae(&pitch_reading);
            let accent = g
                .pitch
                .first()
                .map(|&p| hanstat_reading_core::ja::Accent::of(p, morae.len()));
            let accent_color = accent.map(|a| resolve_pitch_color(a, pop_cfg, app_th));
            if let (Some(&downstep), false) = (g.pitch.first(), morae.is_empty()) {
                let heights = hanstat_reading_core::ja::pitch_heights(downstep, morae.len());
                let col = match accent_color {
                    Some(c) if pop_cfg.pitch_colors => c,
                    _ => rth.subtle(),
                };
                let line = rth.subtle();
                let mut kana = div().flex().items_baseline();
                for (i, m) in morae.iter().enumerate() {
                    let mut el = div().text_color(col).child(
                        pctx.text(ix, 100 + i, if i == 0 { "\n" } else { "" }, m.to_string())
                            .joined(100, 100 + morae.len() - 1),
                    );
                    if pop_cfg.pitch_line {
                        el = el.border_color(line).pt(px(1.0));
                        if heights[i] {
                            el = el.border_t_1();
                        }
                        if downstep as usize == i + 1 {
                            el = el.border_r_1();
                        }
                    }
                    kana = kana.child(el);
                }
                reading_row = reading_row.child(kana).child(
                    div()
                        .text_color(rth.subtle())
                        .font_weight(FontWeight::NORMAL)
                        .text_size(px(pctx.read_fs * 0.85))
                        .child(pctx.text(
                            ix,
                            500,
                            " ",
                            format!(
                                "[{}]",
                                g.pitch
                                    .iter()
                                    .map(|p| p.to_string())
                                    .collect::<Vec<_>>()
                                    .join("·")
                            ),
                        )),
                );
            }
            if morae.is_empty() && !g.reading_tones.is_empty() {
                // One word and one text, so that it is selected and copied as one.
                let mut reading = String::new();
                let mut tones = Vec::new();
                for (syl, tone) in &g.reading_tones {
                    // As in xī'ān.
                    if tones_apply
                        && !reading.is_empty()
                        && syl.starts_with(|c| "aāáǎàeēéěèoōóǒò".contains(c))
                    {
                        reading.push('\'');
                    }
                    let col = if pop_cfg.tone_colors && tones_apply {
                        resolve_tone_color(*tone, pop_cfg, app_th)
                    } else {
                        rth.subtle()
                    };
                    let start = reading.len();
                    reading.push_str(syl);
                    tones.push((start..reading.len(), HighlightStyle::color(col)));
                }
                reading_row =
                    reading_row.child(pctx.text(ix, 100, "\n", reading).highlights(tones));
            }
            // The IPA stands over the word when nothing else does.
            let read = !morae.is_empty() || !g.reading_tones.is_empty();
            let mut pron = (!g.pron.is_empty()).then(|| {
                div()
                    .text_size(px(pctx.read_fs))
                    .text_color(rth.subtle())
                    .child(pctx.text(
                        ix,
                        if read { 4000 } else { 600 },
                        if read { " " } else { "\n" },
                        g.pron.join(" · "),
                    ))
            });
            if !read && let Some(pron) = pron.take() {
                reading_row = reading_row.child(pron);
            }

            let gender_article = g.gender.and_then(|gd| gd.article(lang_for_word));
            let gender_color = g.gender.map(|gd| resolve_gender_color(gd, pop_cfg, app_th));
            let word_before = if gender_article.is_some() { " " } else { "\n" };
            let word_color = match (accent_color, gender_color) {
                (Some(c), _) if pop_cfg.pitch_colors_word => c,
                (_, Some(c)) if pop_cfg.gender_colors_word => c,
                _ => rth.text(),
            };
            let word_tone = |i: usize| {
                let (_, tone) = g.reading_tones.get(i)?;
                (pop_cfg.tone_colors_word && tones_apply)
                    .then(|| resolve_tone_color(*tone, pop_cfg, app_th))
            };
            let mut tones = Vec::new();
            let han = g
                .headword
                .char_indices()
                .filter(|&(_, c)| hanstat::chars::is_han(c));
            for (i, (at, ch)) in han.enumerate() {
                if let Some(col) = word_tone(i) {
                    tones.push((at..at + ch.len_utf8(), HighlightStyle::color(col)));
                }
            }
            let headword_el = div()
                .flex()
                .flex_col()
                .items_center()
                .min_w_0()
                .when(read || !g.pron.is_empty(), |d| d.child(reading_row))
                .child(
                    div()
                        .text_size(px(pctx.head_fs))
                        .line_height(px((pctx.head_fs * 1.3).round()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(word_color)
                        .child(
                            pctx.text(ix, 1000, word_before, g.headword.clone())
                                .highlights(tones),
                        ),
                );

            let mut header = div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .id(("pop-word", id_base + gi))
                        .cursor(CursorStyle::IBeam)
                        .flex()
                        .flex_wrap()
                        .items_end()
                        .gap_x(px(8.0))
                        .min_w_0()
                        .when_some(gender_article, |d, art| {
                            let pill_col = if pop_cfg.gender_colors {
                                gender_color.unwrap_or_else(|| rth.accent())
                            } else {
                                rth.subtle()
                            };
                            d.child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(5.0))
                                    .bg(with_alpha(pill_col, 0.14))
                                    .border_1()
                                    .border_color(with_alpha(pill_col, 0.35))
                                    .text_size(px((pctx.read_fs * 0.85).max(11.0)))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pill_col)
                                    .child(pctx.text(ix, 900, "\n", art)),
                            )
                        })
                        .child(headword_el)
                        .children(pron)
                        .when(
                            matches!(
                                anki_raw_status,
                                Some(hanstat::anki::Status::New | hanstat::anki::Status::Learning)
                            ),
                            |d| {
                                let (badge_txt, badge_col, badge_ink) = match anki_raw_status {
                                    Some(hanstat::anki::Status::Learning) => {
                                        ("Anki Learning", app_th.peach, app_th.peach_ink)
                                    }
                                    _ => ("Anki New", app_th.blue, app_th.blue_ink),
                                };
                                d.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(5.0))
                                        .bg(with_alpha(badge_col, 0.16))
                                        .border_1()
                                        .border_color(with_alpha(badge_col, 0.40))
                                        .text_size(px((pctx.read_fs * 0.78).max(10.5)))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(badge_ink)
                                        .child(pctx.text(ix, 5000, " ", badge_txt)),
                                )
                            },
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(4.0))
                        .child(match known_state {
                            WordKnownState::Unknown => div()
                                .id(("pop-known", id_base + gi))
                                .w(app_th.sz(26.0))
                                .h(app_th.sz(26.0))
                                .rounded(px(6.0))
                                .bg(with_alpha(app_th.green, 0.14))
                                .border_1()
                                .border_color(with_alpha(app_th.green, 0.32))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .tooltip(tip("Mark word as Known (A)", app_th.dark))
                                .on_click({
                                    let app_c = pctx.app_ent.clone();
                                    move |_, _, cx| {
                                        app_c.update(cx, |this, cx| {
                                            this.mark_word_known_for(
                                                &word_for_known,
                                                lang_for_word,
                                                cx,
                                            );
                                            this.notify_dict_popup(cx);
                                        });
                                    }
                                })
                                .child(icon(Icon::Check, 13.0, true, app_th.green_ink))
                                .into_any_element(),
                            WordKnownState::RemovableKnown => div()
                                .id(("pop-unknown", id_base + gi))
                                .w(app_th.sz(26.0))
                                .h(app_th.sz(26.0))
                                .rounded(px(6.0))
                                .bg(with_alpha(app_th.red, 0.12))
                                .border_1()
                                .border_color(with_alpha(app_th.red, 0.30))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .tooltip(tip("Remove from known vocabulary (A)", app_th.dark))
                                .on_click({
                                    let app_c = pctx.app_ent.clone();
                                    move |_, _, cx| {
                                        app_c.update(cx, |this, cx| {
                                            this.mark_word_unknown(
                                                &word_for_unknown,
                                                lang_for_word,
                                                cx,
                                            );
                                            this.notify_dict_popup(cx);
                                        });
                                    }
                                })
                                .child(icon(Icon::Minus, 13.0, true, app_th.red_ink))
                                .into_any_element(),
                            WordKnownState::FromAnki(st) => div()
                                .id(("pop-known-anki", id_base + gi))
                                .w(app_th.sz(26.0))
                                .h(app_th.sz(26.0))
                                .rounded(px(6.0))
                                .bg(with_alpha(app_th.green, 0.08))
                                .border_1()
                                .border_color(with_alpha(app_th.green, 0.22))
                                .opacity(0.68)
                                .flex()
                                .items_center()
                                .justify_center()
                                .tooltip(tip(
                                    format!("Known in Anki ({})", st.label()),
                                    app_th.dark,
                                ))
                                .child(icon(Icon::Check, 13.0, true, app_th.green_ink))
                                .into_any_element(),
                        })
                        .child(
                            div()
                                .id(("pop-name", id_base + gi))
                                .w(app_th.sz(26.0))
                                .h(app_th.sz(26.0))
                                .rounded(px(6.0))
                                .bg(with_alpha(
                                    app_th.yellow,
                                    if is_name_active { 0.34 } else { 0.14 },
                                ))
                                .border_1()
                                .border_color(with_alpha(
                                    app_th.yellow,
                                    if is_name_active { 0.75 } else { 0.32 },
                                ))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .tooltip(tip(
                                    if is_name_active {
                                        "Marked as character Name / term — click to remove"
                                    } else {
                                        "Force word as a character Name / proper term"
                                    },
                                    app_th.dark,
                                ))
                                .on_click({
                                    let app_c = pctx.app_ent.clone();
                                    move |_, _, cx| {
                                        app_c.update(cx, |this, cx| {
                                            this.toggle_word_name(&word_for_name, lang_for_word, cx);
                                            this.notify_dict_popup(cx);
                                        });
                                    }
                                })
                                .child(icon(Icon::User, 13.0, is_name_active, app_th.yellow_ink)),
                        )
                        .child({
                            let word=g.book_word.clone();
                            let entity=pctx.app_ent.clone();
                            div().id(("popup-timeline",id_base+gi)).cursor_pointer()
                                .text_color(app_th.mauve_ink).text_size(app_th.sz(12.))
                                .child("History").on_click(move|_,_,cx|entity.update(cx,|app,cx|{
                                    crate::views::progress::vocabulary::open(app,lang_for_word,Some(word.clone()),cx);
                                }))
                        })
                        .child({
                            let saved = app.saved_words.contains(&g.book_word);
                            let saving = app.saving_words.contains(&g.book_word);
                            let app_c = pctx.app_ent.clone();
                            let (label, color, ink) = if saved {
                                (
                                    "Saved to word list — click to unsave",
                                    app_th.green,
                                    app_th.green_ink,
                                )
                            } else if saving {
                                ("Updating saved words…", app_th.mauve, rth.muted())
                            } else {
                                (
                                    "Save word to this book for CSV export",
                                    app_th.mauve,
                                    app_th.mauve_ink,
                                )
                            };
                            div()
                                .id(("pop-save-word", id_base + gi))
                                .w(app_th.sz(26.0))
                                .h(app_th.sz(26.0))
                                .rounded(px(6.0))
                                .bg(with_alpha(color, if saved { 0.24 } else { 0.16 }))
                                .border_1()
                                .border_color(with_alpha(color, if saved { 0.62 } else { 0.38 }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .tooltip(tip(label, app_th.dark))
                                .when(!saving, |b| {
                                    b.cursor(CursorStyle::PointingHand).on_click(
                                        move |_, _, cx| {
                                            app_c.update(cx, |this, cx| {
                                                this.save_popup_word(level, gi, cx)
                                            });
                                        },
                                    )
                                })
                                .child(icon(Icon::BookBookmark, 13.0, saved, ink))
                        })
                        .when(pop_cfg.anki.enabled && configured, |d| {
                            let group_for_anki = g.clone();
                            let unlisted_key = g.book_word.clone();
                            let cloze_for_anki = crate::dict_popup::extract_surrounding_cloze_for_lang(
                                &pctx.para_excerpt,
                                pctx.source_byte_start,
                                &g.written,
                                lang_for_word,
                                &lookup.highlight_byte_ranges,
                            );
                            let title_for_anki = pctx.book_title.clone();
                            let freq_titles_for_anki = pctx.installed_freq_titles.clone();
                            let chapter_for_anki = pctx.source_chapter_idx;
                            let para_for_anki = pctx.source_para_idx;
                            let anki_profile = pop_cfg.anki.profile(lang_for_word);
                            let allow_dups = anki_profile.allow_duplicates;
                            let quick_add = anki_profile.quick_add;
                            let scope_noun = anki_profile.duplicate_scope.location_noun();
                            let anki_state =
                                app.popup_anki_state(&g.book_word, &g.headword, lang_for_word);
                            let w_browse = if !g.headword.is_empty() {
                                g.headword.clone()
                            } else {
                                g.book_word.clone()
                            };
                            let app_c = pctx.app_ent.clone();
                            let add_action = std::rc::Rc::new(
                                move |force_dup: bool, preview: bool, cx: &mut gpui::App| {
                                    app_c.update(cx, |this, cx| {
                                        let (typed_r, typed_d) = if group_for_anki.unlisted {
                                            this.popup_unlisted_typed
                                                .get(&unlisted_key)
                                                .cloned()
                                                .unwrap_or_default()
                                        } else {
                                            (String::new(), String::new())
                                        };
                                        let data = crate::dict_popup::anki_card_data_from_group(
                                            &group_for_anki,
                                            lang_for_word,
                                            typed_r,
                                            typed_d,
                                            freq_titles_for_anki.clone(),
                                            cloze_for_anki.clone(),
                                            title_for_anki.clone(),
                                        );
                                        if preview {
                                            this.open_anki_card_preview(
                                                data,
                                                chapter_for_anki,
                                                para_for_anki,
                                                cx,
                                            );
                                        } else {
                                            this.anki_connect_add_lookup(
                                                data,
                                                chapter_for_anki,
                                                para_for_anki,
                                                force_dup,
                                                cx,
                                            );
                                        }
                                    });
                                },
                            );
                            let app_browse = pctx.app_ent.clone();
                            d.child(match anki_state {
                                PopupAnkiState::CanAdd => {
                                    let add = add_action.clone();
                                    div()
                                        .id(("pop-anki", id_base + gi))
                                        .w(app_th.sz(26.0))
                                        .h(app_th.sz(26.0))
                                        .rounded(px(6.0))
                                        .bg(with_alpha(app_th.mauve, 0.16))
                                        .border_1()
                                        .border_color(with_alpha(app_th.mauve, 0.38))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .tooltip(tip(
                                            if quick_add {
                                                "Add word to Anki (Shift+click to preview & edit fields)"
                                            } else {
                                                "Preview & add word to Anki"
                                            },
                                            app_th.dark,
                                        ))
                                        .on_click(move |ev: &gpui::ClickEvent, _, cx| {
                                            let open_prev = !quick_add || ev.modifiers().shift;
                                            add(false, open_prev, cx);
                                        })
                                        .child(icon(Icon::Cards, 13.0, false, app_th.mauve_ink))
                                        .into_any_element()
                                }
                                PopupAnkiState::Adding => div()
                                    .id(("pop-anki-adding", id_base + gi))
                                    .w(app_th.sz(26.0))
                                    .h(app_th.sz(26.0))
                                    .rounded(px(6.0))
                                    .bg(rth.desk())
                                    .border_1()
                                    .border_color(rth.border())
                                    .opacity(0.55)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .tooltip(tip("Adding to Anki…", app_th.dark))
                                    .child(icon(Icon::Cards, 13.0, false, rth.muted()))
                                    .into_any_element(),
                                PopupAnkiState::Duplicate if allow_dups => {
                                    let add = add_action.clone();
                                    div()
                                        .id(("pop-anki-dup-add", id_base + gi))
                                        .w(app_th.sz(26.0))
                                        .h(app_th.sz(26.0))
                                        .rounded(px(6.0))
                                        .bg(with_alpha(app_th.mauve, 0.10))
                                        .border_1()
                                        .border_color(with_alpha(app_th.mauve, 0.32))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .tooltip(tip(
                                            format!("Already in {scope_noun} — click to add another card (Shift+click to preview)"),
                                            app_th.dark,
                                        ))
                                        .on_click(move |ev: &gpui::ClickEvent, _, cx| {
                                            add(true, !quick_add || ev.modifiers().shift, cx);
                                        })
                                        .child(icon(Icon::Cards, 13.0, true, app_th.mauve_ink))
                                        .into_any_element()
                                }
                                PopupAnkiState::Duplicate => {
                                    let add = add_action.clone();
                                    div()
                                        .id(("pop-anki-dup", id_base + gi))
                                        .w(app_th.sz(26.0))
                                        .h(app_th.sz(26.0))
                                        .rounded(px(6.0))
                                        .bg(rth.desk())
                                        .border_1()
                                        .border_color(rth.border())
                                        .opacity(0.52)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .tooltip(tip(
                                            format!("Already in {scope_noun} — click to view in Anki, Shift+click to add anyway"),
                                            app_th.dark,
                                        ))
                                        .on_click(move |ev: &gpui::ClickEvent, _, cx| {
                                            if ev.modifiers().shift {
                                                add(true, !quick_add, cx);
                                            } else {
                                                app_browse.update(cx, |this, cx| {
                                                    this.open_anki_gui_browse(w_browse.clone(), cx);
                                                });
                                            }
                                        })
                                        .child(icon(Icon::Cards, 13.0, true, rth.muted()))
                                        .into_any_element()
                                }
                                PopupAnkiState::Added => {
                                    let add = add_action.clone();
                                    div()
                                        .id(("pop-anki-added", id_base + gi))
                                        .w(app_th.sz(26.0))
                                        .h(app_th.sz(26.0))
                                        .rounded(px(6.0))
                                        .bg(with_alpha(app_th.green, 0.16))
                                        .border_1()
                                        .border_color(with_alpha(app_th.green, 0.38))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .tooltip(tip(
                                            if allow_dups {
                                                "Added to Anki — click to view in Anki Browser, Shift+click to add another"
                                            } else {
                                                "Added to Anki — click to view in Anki Browser, Shift+click to add anyway"
                                            },
                                            app_th.dark,
                                        ))
                                        .on_click(move |ev: &gpui::ClickEvent, _, cx| {
                                            if ev.modifiers().shift {
                                                add(true, !quick_add, cx);
                                            } else {
                                                app_browse.update(cx, |this, cx| {
                                                    this.open_anki_gui_browse(w_browse.clone(), cx);
                                                });
                                            }
                                        })
                                        .child(icon(Icon::Cards, 13.0, true, app_th.green_ink))
                                        .into_any_element()
                                }
                            })
                        }),
                );

            let mut badges = div().flex().flex_wrap().items_center().gap(px(5.0));
            let badge_part = Cell::new(7000);
            let badge = |label: String, tint: Hsla, ink: Hsla| {
                let part = badge_part.get();
                badge_part.set(part + 1);
                let before = if part == 7000 { "\n" } else { " " };
                pill_shell(tint, ink, rth.dark).child(pctx.text(ix, part, before, label))
            };
            let mut any_badge = false;
            if !pop_cfg.show_levels {
                // Level pills turned off in the popup settings.
            } else if lang_for_word.is_ko() {
                if let Some(lvl) = hanstat::korean::curriculum_level(&g.headword) {
                    badges = badges.child(
                        div()
                            .id(("pop-lvl", id_base + gi * 16))
                            .tooltip(tip(
                                "National Institute of Korean Language curriculum",
                                rth.dark,
                            ))
                            .child(badge(format!("NIKL {lvl}"), rth.accent(), rth.accent())),
                    );
                    any_badge = true;
                }
            } else if lang_for_word.is_ja() {
                if let Some((lvl, approx)) = hanstat::japanese::level_or_frequency_band(&g.headword)
                {
                    let (tooltip_text, label) = if approx {
                        (
                            "Approximate level (≈ by frequency, Jiten Novel)",
                            format!("≈ {}", hanstat::japanese::level_name(lvl)),
                        )
                    } else {
                        (
                            "JLPT level from Jonathan Waller's unofficial lists",
                            format!("JLPT {}", hanstat::japanese::level_name(lvl)),
                        )
                    };
                    badges = badges.child(
                        div()
                            .id(("pop-lvl", id_base + gi * 16))
                            .tooltip(tip(tooltip_text, rth.dark))
                            .child(badge(label, rth.accent(), rth.accent())),
                    );
                    any_badge = true;
                }
            } else if lang_for_word.is_latin() {
                if let Some(curr) =
                    hanstat_reading_core::vocab::Curriculum::for_european(lang_for_word)
                    && let Some(lvl) = hanstat_reading_core::vocab::word_level(curr, &g.headword)
                {
                    let label = format!("≈ CEFR {}", hanstat_reading_core::vocab::cefr_name(lvl));
                    badges = badges.child(
                        div()
                            .id(("pop-lvl", id_base + gi * 16))
                            .tooltip(tip(
                                "Frequency-calibrated CEFR band (CC BY-SA 4.0)",
                                rth.dark,
                            ))
                            .child(badge(label, rth.accent(), rth.accent())),
                    );
                    any_badge = true;
                }
            } else {
                for (li, ll) in level_lists.iter().enumerate() {
                    if let Some(n) = ll.level(&g.headword) {
                        let (list_name, lvl_str) = ll.parts(n);
                        badges = badges.child(
                            div()
                                .id(("pop-lvl", id_base + gi * 16 + li))
                                .tooltip(tip(ll.name(), rth.dark))
                                .child(badge(
                                    format!("{list_name} {lvl_str}"),
                                    rth.accent(),
                                    rth.accent(),
                                )),
                        );
                        any_badge = true;
                    }
                }
            }
            if !g.trace.is_empty() {
                badges = badges.child(badge(g.trace.join(" ← "), rth.accent(), rth.accent()));
                any_badge = true;
            }
            for (label, slot) in
                pop_cfg.frequency_badges(&g.freqs_full, &pctx.installed_freq_titles)
            {
                let (tint, ink) = rth.frequency_badge_colors(slot);
                badges = badges.child(badge(label, tint, ink).whitespace_normal());
                any_badge = true;
            }
            let group_meta = lookup.meta.get(gi);
            let counts_str = group_meta.and_then(|m| m.counts_line.clone()).or_else(|| {
                pop_cfg
                    .show_counts
                    .then(|| {
                        let key = if lang_for_word.is_ja() {
                            &g.book_word
                        } else {
                            &g.headword
                        };
                        let in_book = book_counts.and_then(|c| c.get(key)).map(|c| c.0);
                        let in_lib = lib_counts.and_then(|c| c.get(key));
                        crate::dict_popup::counts_line(in_book, in_lib)
                    })
                    .flatten()
            });
            let mut meta_parts: Vec<String> = Vec::new();
            let mut meta_tip: Option<String> = None;
            if let Some(cs) = counts_str {
                meta_parts.push(cs);
            }
            if pop_cfg.show_lookups
                && let Some((count, first, last)) = group_meta.and_then(|m| m.lookup_stats)
                && count >= 2
            {
                meta_tip = Some(format!(
                    "First looked up on {}, last on {}. Popups shown for 1s count.",
                    rs::date_of(first),
                    rs::date_of(last)
                ));
                meta_parts.push(format!("Looked up {count}×"));
            }
            let has_meta = !meta_parts.is_empty();
            if !g.forms.is_empty() || any_badge || has_meta {
                let mut hdr_col = div().flex().flex_col().gap(px(5.0)).child(header);
                if !g.forms.is_empty() {
                    hdr_col = hdr_col.child(
                        div()
                            .id(("pop-forms", id_base + gi))
                            .w_full()
                            .text_size(px((pctx.pop_fs * 1.12).round()))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rth.subtle())
                            .tooltip(tip(
                                "Other written forms (Traditional / Simplified / variants)",
                                rth.dark,
                            ))
                            .child(pctx.text(ix, 6000, "\n", g.forms.join(" · "))),
                    );
                }
                if any_badge {
                    hdr_col = hdr_col.child(badges);
                }
                if has_meta {
                    let meta_str = meta_parts.join(" · ");
                    let tip_str = meta_tip.unwrap_or_else(|| {
                        "Occurrences in this book and across your Library".to_owned()
                    });
                    hdr_col = hdr_col.child(
                        div()
                            .id(("pop-meta-line", id_base + gi))
                            .text_size(gpui::rems(11.0 / 16.0))
                            .text_color(rth.muted())
                            .tooltip(tip(tip_str, rth.dark))
                            .child(pctx.text(ix, 9000, "\n", meta_str)),
                    );
                }
                header = hdr_col;
            }

            div()
                .w_full()
                .min_w_0()
                .pb(px(4.0))
                .when(gi > 0, |d| {
                    d.mt(px(6.0))
                        .pt(px(10.0))
                        .border_t_1()
                        .border_color(rth.border())
                })
                .child(header)
                .into_any_element()
        }

        PopupRow::UnlistedBox { gi } => {
            let Some(g) = lookup.groups.get(*gi) else {
                return div().into_any_element();
            };
            let mut unlisted_box = div()
                .w_full()
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(with_alpha(rth.muted(), if rth.dark { 0.12 } else { 0.08 }))
                .border_1()
                .border_color(rth.border())
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(rth.subtle())
                        .child(pctx.text(
                            ix,
                            0,
                            "\n",
                            "Not in your dictionaries. Enter an optional reading & definition for Anki:",
                        )),
                );
            if app.popup_unlisted_word == g.book_word {
                unlisted_box = unlisted_box
                    .child(app.popup_unlisted_reading_input.clone())
                    .child(app.popup_unlisted_def_input.clone());
            }
            div()
                .w_full()
                .pb(px(6.0))
                .child(unlisted_box)
                .into_any_element()
        }

        PopupRow::DictHeader {
            gi,
            ei,
            is_collapsed,
        } => {
            let Some(entry) = lookup.groups.get(*gi).and_then(|g| g.entries.get(*ei)) else {
                return div().into_any_element();
            };
            let gi = *gi;
            let ei = *ei;
            let is_collapsed = *is_collapsed;
            let dt_tog = entry.dict_title.clone();
            let arrow = if is_collapsed { "▸" } else { "▾" };
            let show_name = app.dict_engine.config.show_dict_names;
            let app_c = pctx.app_ent.clone();
            let bar_el = if show_name {
                section_bar(
                    ("pop-dict-hdr", id_base + gi * 64 + ei),
                    pctx.text(ix, 0, "\n", entry.dict_title.clone()).action(),
                    is_collapsed,
                    rth.accent(),
                    with_alpha(rth.border(), 0.75),
                    with_alpha(rth.muted(), 0.14),
                    app_th,
                )
            } else {
                div()
                    .id(("pop-dict-hdr", id_base + gi * 64 + ei))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor(CursorStyle::PointingHand)
                    .text_size(px(12.0))
                    .text_color(rth.subtle())
                    .child(arrow)
                    .child(div().flex_1().h(px(1.0)).bg(rth.border()))
            };
            div()
                .w_full()
                .min_w_0()
                .when(show_name, |d| {
                    d.pt(px(if ei == 0 { 2.0 } else { 6.0 })).pb(px(2.0))
                })
                .child(bar_el.on_click(move |_, _, cx| {
                    app_c.update(cx, |this, cx| {
                        // The end of a drag over the bar.
                        if this.popup_has_selection() {
                            return;
                        }
                        this.toggle_popup_dict_collapsed(level, gi, ei, &dt_tog, !is_collapsed, cx);
                    });
                }))
                .into_any_element()
        }

        PopupRow::GlossLine {
            gi,
            ei,
            li,
            is_summary,
            open_now,
            fold_key,
        } => {
            let Some(entry) = lookup.groups.get(*gi).and_then(|g| g.entries.get(*ei)) else {
                return div().into_any_element();
            };
            let Some(line) = entry.lines.get(*li) else {
                return div().into_any_element();
            };
            let prev_kind = li
                .checked_sub(1)
                .and_then(|pi| entry.lines.get(pi))
                .map(|l| l.kind);
            let gi = *gi;
            let ei = *ei;
            let li = *li;
            let is_summary = *is_summary;
            let open_now = *open_now;

            let indent = if line.depth > 1 {
                (line.depth - 1) as f32 * 14.0
            } else {
                0.0
            };

            // Lines composed solely of tag pills (e.g. Jitendex `[exp] [adjective]` or
            // `[1-dan] [transitive]`) render as compact rounded mini-chips.
            let is_pill_row = !is_summary
                && line.kind == GlossLineKind::Plain
                && line.marker.is_empty()
                && !line.spans.is_empty()
                && line.spans.iter().any(|s| s.pill != GlossPill::None)
                && line.spans.iter().all(|s| {
                    (s.pill != GlossPill::None && s.link.is_none()) || s.text.trim().is_empty()
                });

            if is_pill_row {
                let chip_fs = (pctx.pop_fs * 0.78).round().max(10.0);
                let chip_lh = (chip_fs * 1.25).round();
                let mut chips = div()
                    .id(("pop-gl", id_base + gi * 4096 + ei * 256 + li))
                    .w_full()
                    .min_w_0()
                    .pl(px(indent))
                    .when(li > 0, |d| d.pt(px(4.0)))
                    .pb(px(3.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.0))
                    .font_family(pctx.popup_font.clone());
                let spans = &line.spans;
                let mut si = 0usize;
                let mut first_chip = true;
                while si < spans.len() {
                    let first = &spans[si];
                    if first.pill == GlossPill::None {
                        si += 1;
                        continue;
                    }
                    let mut sj = si;
                    let mut label = String::new();
                    while sj < spans.len()
                        && spans[sj].pill == first.pill
                        && spans[sj].pill_id == first.pill_id
                    {
                        label.push_str(spans[sj].text.trim());
                        sj += 1;
                    }
                    if !label.is_empty() {
                        let (bg, fg) = gloss_pill_colors(first, rth, app_th);
                        let is_lookupable_chip = level < 2
                            && matches!(
                                first.pill,
                                GlossPill::Own
                                    | GlossPill::Variant
                                    | GlossPill::Simplified
                                    | GlossPill::Traditional
                            );
                        let before = if first_chip { "\n" } else { " " };
                        first_chip = false;
                        let mut chip_content = pctx.text(ix, si, before, label);
                        if is_lookupable_chip {
                            chip_content =
                                chip_content.lookup(entry.dict_idx, Vec::new(), false, true);
                        }
                        chips = chips.child(
                            div()
                                .px(px(5.5))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(bg)
                                .text_color(fg)
                                .text_size(px(chip_fs))
                                .line_height(px(chip_lh))
                                .font_weight(FontWeight::MEDIUM)
                                .child(chip_content),
                        );
                    }
                    si = sj;
                }
                return chips.into_any_element();
            }

            let mut buf = String::new();
            let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
            let mut arrow_len = 0;

            if is_summary {
                let start = buf.len();
                buf.push_str(if open_now { "▾ " } else { "▸ " });
                arrow_len = buf.len();
                highlights.push((
                    start..buf.len(),
                    HighlightStyle {
                        color: Some(rth.accent()),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..HighlightStyle::default()
                    },
                ));
            }

            let mut spaced = true;
            let mut si = 0usize;
            let spans = &line.spans;
            let mut links: Vec<(Range<usize>, String)> = Vec::new();
            let mut link = |range: Range<usize>, sp: &GlossSpan| {
                if let Some(q) = sp.link.as_deref().map(str::trim).filter(|q| !q.is_empty())
                    && !range.is_empty()
                {
                    links.push((range, q.to_owned()));
                }
            };
            while si < spans.len() {
                let first = &spans[si];
                if first.pill == GlossPill::None {
                    let start = buf.len();
                    buf.push_str(&first.text);
                    let end = buf.len();
                    link(start..end, first);
                    if end > start {
                        let hl = gloss_span_highlight(first, is_summary, rth, app_th);
                        if hl != HighlightStyle::default() {
                            highlights.push((start..end, hl));
                        }
                        if let Some(last_ch) = first.text.chars().last() {
                            spaced = last_ch.is_whitespace();
                        }
                    }
                    si += 1;
                    continue;
                }
                let mut sj = si;
                while sj < spans.len()
                    && spans[sj].pill == first.pill
                    && spans[sj].pill_id == first.pill_id
                {
                    sj += 1;
                }
                if !spaced {
                    buf.push(' ');
                }
                let pill_start = buf.len();
                buf.push('\u{2009}');
                for sp in &spans[si..sj] {
                    let at = buf.len();
                    buf.push_str(sp.text.trim());
                    link(at..buf.len(), sp);
                }
                buf.push('\u{2009}');
                let pill_end = buf.len();
                highlights.push((
                    pill_start..pill_end,
                    gloss_span_highlight(first, false, rth, app_th),
                ));
                spaced = false;
                if sj < spans.len()
                    && spans[sj].pill == GlossPill::None
                    && spans[sj]
                        .text
                        .chars()
                        .next()
                        .is_some_and(|c| !c.is_whitespace())
                {
                    buf.push(' ');
                    spaced = true;
                }
                si = sj;
            }

            if buf.trim().is_empty() {
                return div().into_any_element();
            }

            let all_small = !spans.is_empty()
                && spans
                    .iter()
                    .filter(|s| !s.text.trim().is_empty())
                    .all(|s| s.small);
            let (row_fs, row_lh) = match line.kind {
                GlossLineKind::Footer => (
                    (pctx.pop_fs * 0.78).round().max(10.0),
                    (pctx.pop_fs * 1.15).round().max(13.0),
                ),
                GlossLineKind::Note => (
                    (pctx.pop_fs * 0.88).round().max(10.5),
                    (pctx.body_lh * 0.90).round().max(14.0),
                ),
                GlossLineKind::Example if all_small => (
                    (pctx.pop_fs * 0.85).round().max(10.5),
                    (pctx.body_lh * 0.88).round().max(14.0),
                ),
                GlossLineKind::Example => (
                    (pctx.pop_fs * 0.94).round().max(11.0),
                    (pctx.body_lh * 0.94).round().max(15.0),
                ),
                GlossLineKind::Plain if all_small => (
                    (pctx.pop_fs * 0.86).round().max(10.5),
                    (pctx.body_lh * 0.88).round().max(14.0),
                ),
                GlossLineKind::Plain => (pctx.pop_fs, pctx.body_lh),
            };
            let is_callout = matches!(line.kind, GlossLineKind::Example | GlossLineKind::Note);
            let top_pad = match line.kind {
                GlossLineKind::Footer => 3.0,
                GlossLineKind::Example if prev_kind != Some(GlossLineKind::Example) => 2.5,
                GlossLineKind::Note if prev_kind != Some(GlossLineKind::Note) => 2.5,
                GlossLineKind::Plain
                    if !line.marker.is_empty()
                        && line.marker != "•"
                        && matches!(
                            prev_kind,
                            Some(GlossLineKind::Example | GlossLineKind::Note)
                        ) =>
                {
                    3.0
                }
                _ => 0.0,
            };
            let bot_pad = match line.kind {
                GlossLineKind::Footer => 1.0,
                GlossLineKind::Example => 1.5,
                GlossLineKind::Note => 2.0,
                GlossLineKind::Plain => 2.5,
            };

            let track_hover = !is_summary && level < 2;
            let marked = line.depth > 0 && !line.marker.is_empty();
            let mut text_el = pctx
                .piece(ix, 1, if marked { " " } else { "\n" }, arrow_len, buf)
                .highlights(highlights)
                .lookup(
                    entry.dict_idx,
                    links,
                    line.kind == GlossLineKind::Example,
                    track_hover,
                );
            if is_summary {
                text_el = text_el.action();
            }

            let mut row_div = div()
                .id(("pop-gl", id_base + gi * 4096 + ei * 256 + li))
                .w_full()
                .min_w_0()
                .pl(px(indent))
                .when(top_pad > 0.0, |d| d.pt(px(top_pad)))
                .pb(px(bot_pad))
                .flex()
                .items_start()
                .gap(px(4.0))
                .cursor(CursorStyle::IBeam)
                .font_family(pctx.popup_font.clone())
                .text_size(px(row_fs))
                .line_height(px(row_lh))
                .text_color(if line.kind == GlossLineKind::Footer {
                    rth.muted()
                } else {
                    rth.text()
                });

            if line.depth > 0 {
                let marker_col = if line.marker == "•" {
                    rth.muted()
                } else {
                    rth.accent()
                };
                row_div = row_div.child(
                    div()
                        .w(px(18.0))
                        .flex_none()
                        .font_weight(if line.marker == "•" {
                            FontWeight::NORMAL
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .text_color(marker_col)
                        .when(marked, |d| {
                            d.child(pctx.text(ix, 0, "\n", line.marker.clone()))
                        }),
                );
            }

            let content_el = if is_callout {
                let bar_col = match line.kind {
                    GlossLineKind::Example => {
                        with_alpha(app_th.teal, if rth.dark { 0.50 } else { 0.42 })
                    }
                    _ => with_alpha(rth.accent(), if rth.dark { 0.42 } else { 0.34 }),
                };
                div()
                    .flex_1()
                    .min_w_0()
                    .pl(px(7.0))
                    .border_l_2()
                    .border_color(bar_col)
                    .child(text_el)
            } else {
                div().flex_1().min_w_0().child(text_el)
            };

            row_div = row_div.child(content_el);

            if let Some(fk) = fold_key.clone() {
                let app_c = pctx.app_ent.clone();
                row_div = row_div
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(with_alpha(rth.accent(), 0.08)))
                    .rounded(px(4.0))
                    .on_click(move |_, _, cx| {
                        app_c.update(cx, |this, cx| {
                            if this.popup_has_selection() {
                                return;
                            }
                            this.popup_open_folds.insert(fk.clone(), !open_now);
                            this.popup_layout_rev[level.min(2)] =
                                this.popup_layout_rev[level.min(2)].wrapping_add(1);
                            this.notify_dict_popup(cx);
                        });
                    });
            }

            row_div.into_any_element()
        }

        PopupRow::ShowMoreLines {
            gi,
            ei,
            expand_key,
            hidden_remaining,
        } => {
            let ek = expand_key.clone();
            let hidden = *hidden_remaining;
            let app_c = pctx.app_ent.clone();
            div()
                .w_full()
                .pb(px(4.0))
                .child(
                    div()
                        .id(("pop-more-lines", level * 4096 + *gi * 64 + *ei))
                        .mt(px(2.0))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(6.0))
                        .bg(with_alpha(rth.muted(), 0.12))
                        .hover(|s| s.bg(with_alpha(rth.muted(), 0.22)))
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(11.0 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rth.subtle())
                        .on_click(move |_, _, cx| {
                            app_c.update(cx, |this, cx| {
                                this.popup_open_folds.insert(ek.clone(), true);
                                this.popup_layout_rev[level.min(2)] =
                                    this.popup_layout_rev[level.min(2)].wrapping_add(1);
                                this.notify_dict_popup(cx);
                            });
                        })
                        .child(format!(
                            "Show {hidden} more {}",
                            if hidden == 1 { "line" } else { "lines" }
                        )),
                )
                .into_any_element()
        }

        PopupRow::ShowMoreGroups { more } => {
            let more = *more;
            let app_c = pctx.app_ent.clone();
            div()
                .w_full()
                .pt(px(4.0))
                .child(
                    div()
                        .id(("pop-show-more-groups", level))
                        .w_full()
                        .py(px(5.0))
                        .rounded(px(7.0))
                        .bg(with_alpha(rth.muted(), 0.12))
                        .hover(|s| s.bg(with_alpha(rth.muted(), 0.22)))
                        .cursor(CursorStyle::PointingHand)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rth.subtle())
                        .on_click(move |_, _, cx| {
                            app_c.update(cx, |this, cx| {
                                this.expand_all_popup_groups(cx);
                            });
                        })
                        .child(format!(
                            "Show {more} more {}",
                            if more == 1 { "match" } else { "matches" }
                        )),
                )
                .into_any_element()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopupPlacement {
    left: f32,
    top: f32,
    width: f32,
    max_height: f32,
    /// A short entry is at the bottom of its place, next to the word.
    placed_above: bool,
}

const POPUP_MARGIN: f32 = 12.0;
const POPUP_WIDTH: (f32, f32) = (280.0, 920.0);
const POPUP_HEIGHT: (f32, f32) = (160.0, 760.0);

/// Room for the bar above a popup.
fn popup_top_clear(ui_scale: f32) -> f32 {
    (50.0 * ui_scale).round()
}

/// The popup's place and the size to keep once its edges were dragged this
/// far. The other edges stay where they are.
pub fn drag_popup(
    drag: &PopupResizeDrag,
    by: gpui::Point<Pixels>,
    viewport: gpui::Size<Pixels>,
    top_clear: f32,
) -> (PopupPlacement, [f32; 2]) {
    let (dx, dy) = (f32::from(by.x), f32::from(by.y));
    let (mut place, mut size) = (drag.start, drag.start_size);
    let edges = drag.edges;
    let limited = |v: f32, (least, most): (f32, f32), room: f32| v.min(most.min(room)).max(least);
    let (left, right) = (place.left, place.left + place.width);
    if edges.right {
        let room = f32::from(viewport.width) - POPUP_MARGIN - left;
        place.width = limited(place.width + dx, POPUP_WIDTH, room);
    } else if edges.left {
        place.width = limited(place.width - dx, POPUP_WIDTH, right - POPUP_MARGIN);
        place.left = right - place.width;
    }
    if edges.left || edges.right {
        size[0] = place.width.round();
    }
    if edges.top || edges.bottom {
        let (top, bottom) = (f32::from(drag.shown.top()), f32::from(drag.shown.bottom()));
        let grown = if edges.bottom { dy } else { -dy };
        let room = if edges.bottom {
            f32::from(viewport.height) - POPUP_MARGIN - top
        } else {
            bottom - top_clear
        };
        // All of a short entry is there already, so growing starts at the
        // height that others have.
        let from = if grown < 0.0 {
            bottom - top
        } else {
            place.max_height
        };
        let least = POPUP_HEIGHT.0.min(from);
        place.max_height = limited(from + grown, (least, POPUP_HEIGHT.1), room);
        place.placed_above = edges.top;
        place.top = if edges.top {
            bottom - place.max_height
        } else {
            top
        };
        size[1] = place.max_height.max(POPUP_HEIGHT.0).round();
    }
    (place, size)
}

/// Place the dictionary popup without overlapping `word_bounds`:
/// - Vertical text (`vertical == true`): left or right of the looked-up word/column.
/// - Horizontal text (`vertical == false`): below or above the looked-up word/line.
#[allow(clippy::too_many_arguments)]
fn place_lookup_popup(
    word_bounds: Bounds<Pixels>,
    anchor_origin: gpui::Point<Pixels>,
    vertical: bool,
    viewport: gpui::Size<Pixels>,
    desired_w: f32,
    desired_h: f32,
    top_clear: f32,
    margin: f32,
    gap: f32,
) -> PopupPlacement {
    let vp_w = f32::from(viewport.width).max(320.0);
    let vp_h = f32::from(viewport.height).max(260.0);
    let word_left = f32::from(word_bounds.origin.x);
    let word_right = f32::from(word_bounds.right());
    let word_top = f32::from(word_bounds.origin.y);
    let word_bottom = f32::from(word_bounds.bottom());

    if vertical {
        let max_h = desired_h.clamp(160.0, (vp_h - top_clear - margin).max(160.0));
        let pref_w = desired_w.clamp(280.0, (vp_w - margin * 2.0).max(280.0));
        let avail_left = (word_left - gap - margin).max(0.0);
        let avail_right = (vp_w - word_right - gap - margin).max(0.0);
        // In vertical-rl reading, columns to the right are already read, so prefer opening
        // on the right when it fits; otherwise pick whichever side has more room.
        let placed_left = avail_right < pref_w && avail_left > avail_right;
        let side_avail = if placed_left { avail_left } else { avail_right };
        let width = if side_avail >= 120.0 {
            pref_w.min(side_avail)
        } else {
            pref_w.min((vp_w - margin * 2.0).max(120.0))
        };
        let left = if side_avail >= 120.0 {
            if placed_left {
                (word_left - gap - width).max(margin)
            } else {
                (word_right + gap).min((vp_w - margin - width).max(margin))
            }
        } else {
            word_right.clamp(margin, (vp_w - width - margin).max(margin))
        };
        let anchor_y = f32::from(anchor_origin.y);
        let top = anchor_y.clamp(top_clear, (vp_h - margin - max_h).max(top_clear));
        PopupPlacement {
            left,
            top,
            width,
            max_height: max_h,
            placed_above: false,
        }
    } else {
        let width = desired_w.clamp(280.0, (vp_w - margin * 2.0).max(280.0));
        let want_h = desired_h.clamp(160.0, (vp_h - top_clear - margin).max(160.0));
        let avail_below = (vp_h - word_bottom - gap - margin).max(0.0);
        let avail_above = (word_top - top_clear - gap).max(0.0);
        let placed_above = avail_below < want_h && avail_above > avail_below;
        let side_avail = if placed_above {
            avail_above
        } else {
            avail_below
        };
        let max_height = if side_avail >= 100.0 {
            want_h.min(side_avail)
        } else {
            want_h.min((vp_h - top_clear - margin).max(100.0))
        };
        let top = if side_avail >= 100.0 {
            if placed_above {
                (word_top - gap - max_height).max(top_clear)
            } else {
                word_bottom + gap
            }
        } else {
            top_clear
        };
        let anchor_x = f32::from(anchor_origin.x);
        let left = anchor_x.clamp(margin, (vp_w - width - margin).max(margin));
        PopupPlacement {
            left,
            top,
            width,
            max_height,
            placed_above,
        }
    }
}

fn popup_render_ctx(
    app: &YeduApp,
    app_ent: &gpui::Entity<YeduApp>,
    level: usize,
    lookup: &ActiveLookup,
    source: &crate::app::PopupSource,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> PopupRenderCtx {
    let pop_fs = app
        .dict_engine
        .config
        .font_size
        .unwrap_or(13.0)
        .clamp(10.0, 26.0);
    let head_fs = (pop_fs * 1.55).round();
    let read_fs = (pop_fs * 1.02).round();
    let body_lh = (pop_fs * 1.38).round();

    // The book's own text, like the looked-up word (the 简/繁 switch may show it converted).
    let root = if level == 0 {
        Some(lookup)
    } else {
        app.active_lookup.as_ref()
    };
    let para_excerpt = root
        .and_then(|root| app.popup_source_text(root.chapter_idx, root.para_idx))
        .unwrap_or_default();

    let (source_chapter_idx, source_para_idx, source_byte_start) = if level == 0 {
        (
            Some(lookup.chapter_idx),
            Some(lookup.para_idx),
            Some(lookup.byte_start),
        )
    } else if let Some(root) = app.active_lookup.as_ref() {
        (Some(root.chapter_idx), Some(root.para_idx), None)
    } else {
        (None, None, None)
    };
    let installed_freq_titles: Vec<String> = app
        .dict_engine
        .freq_dicts()
        .iter()
        .map(|(_, t)| t.clone())
        .collect();
    let popup_lang = lookup.lang;
    let popup_font = SharedString::from(crate::icons::popup_body_font(popup_lang));
    PopupRenderCtx {
        app_ent: app_ent.clone(),
        level,
        lang: popup_lang,
        book_title: source.title.clone(),
        para_excerpt,
        source_chapter_idx,
        source_para_idx,
        source_byte_start,
        installed_freq_titles,
        pop_fs,
        head_fs,
        read_fs,
        body_lh,
        rth: *rth,
        app_th: *app_th,
        popup_font,
        hover_targets: app.reader_hover_targets.clone(),
        selected: app.popup_selected(level),
        pieces: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_lookup_popup(
    app: &YeduApp,
    app_ent: &gpui::Entity<YeduApp>,
    level: usize,
    lookup: &ActiveLookup,
    source: &crate::app::PopupSource,
    rows: Arc<Vec<PopupRow>>,
    list_state: gpui::ListState,
    scroll: gpui::ScrollHandle,
    viewport: gpui::Size<Pixels>,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> impl IntoElement {
    let pop_cfg_ref = &app.dict_engine.config;
    let custom_pop_theme = if !pop_cfg_ref.popup_theme.is_empty()
        && !matches!(pop_cfg_ref.popup_theme.as_str(), "pages" | "same")
    {
        Some(resolve_reader_theme(
            &pop_cfg_ref.popup_theme,
            &app.custom_themes,
        ))
    } else {
        None
    };
    let rth: &ReaderTheme = custom_pop_theme.as_ref().unwrap_or(rth);
    let pop_th_owned = YeduTheme::for_reader_theme(rth, app.store.settings.text_scale());
    let app_th = if custom_pop_theme.is_some() {
        &pop_th_owned
    } else {
        app_th
    };

    let saved_size = app.dict_engine.config.popup_size;
    let [base_w, base_h] = saved_size.unwrap_or([400.0, 340.0]);
    let raw_w = if level == 0 {
        base_w
    } else {
        (base_w * 0.90).max(300.0)
    };
    let raw_h = if level == 0 {
        base_h
    } else {
        (base_h * 0.85).max(200.0)
    };
    let word = (lookup.chapter_idx, lookup.para_idx, lookup.byte_start);
    let resized = app
        .popup_placed
        .filter(|p| level == 0 && p.word == word && p.viewport == viewport)
        .map(|p| p.place);
    let placement = resized.unwrap_or_else(|| {
        place_lookup_popup(
            lookup.word_bounds,
            lookup.anchor_origin,
            lookup.vertical,
            viewport,
            raw_w,
            raw_h,
            popup_top_clear(app_th.ui_scale),
            POPUP_MARGIN,
            8.0,
        )
    });
    let popup_w = placement.width;
    let left = placement.left;
    let top = placement.top;
    let actual_max_h = placement.max_height;
    let place_above = placement.placed_above;

    let pctx = popup_render_ctx(app, app_ent, level, lookup, source, rth, app_th);
    let popup_lang = pctx.lang;
    let popup_font = pctx.popup_font.clone();
    let (source_para_idx, source_byte_start) = (pctx.source_para_idx, pctx.source_byte_start);

    // Virtualize with `gpui::list` when >14 rows so off-screen dictionary entries cost zero
    // DirectWrite shaping/layout time. Short entries (<= 14 rows) always shrink-wrap tightly
    // to their content even after the user has dragged the popup resize handle.
    let use_virtual_list = rows.len() >= POPUP_LIST_ROWS;
    let body_inner: AnyElement = if use_virtual_list {
        let rows_c = Arc::clone(&rows);
        let pctx_c = pctx.clone();
        gpui::list(list_state, move |ix, _win, cx| {
            let Some(row) = rows_c.get(ix) else {
                return div().into_any_element();
            };
            let app_r = pctx_c.app_ent.read(cx);
            let lookup_opt = if pctx_c.level == 0 {
                app_r.active_lookup.as_ref()
            } else {
                app_r.popup_children.get(pctx_c.level - 1)
            };
            let Some(lk) = lookup_opt else {
                return div().into_any_element();
            };
            render_popup_row(app_r, lk, ix, row, &pctx_c)
        })
        .flex_1()
        .w_full()
        .h_full()
        .min_w_0()
        .min_h_0()
        .into_any_element()
    } else {
        let mut col = div()
            .id(("lookup-body-scroll", level))
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .flex()
            .flex_col();
        for (ix, row) in rows.iter().enumerate() {
            col = col.child(render_popup_row(app, lookup, ix, row, &pctx));
        }
        col.into_any_element()
    };

    let body = PopupBodyTargetReset {
        targets: app.reader_hover_targets.clone(),
        level,
        fill_height: use_virtual_list,
        child: body_inner,
    };

    let grip_col = with_alpha(rth.muted(), 0.55);

    let app_dismiss = app_ent.clone();
    let app_hover = app_ent.clone();
    let app_nested_move = app_ent.clone();
    let targets_move = app.reader_hover_targets.clone();
    let targets_down = app.reader_hover_targets.clone();

    // When an auto-sized popup opens above the word, wrap it in a non-occluding bottom-aligned
    // box so short popups still hug `word_top - gap` without floating away or overlapping.
    let anchor_bottom_above = place_above && !use_virtual_list;

    let mut popup_el = div()
        .id(("reader-lookup-popup", level))
        .occlude()
        .on_hover(move |hovered, _, cx| {
            let h = *hovered;
            app_hover.update(cx, |this, cx| {
                this.set_popup_hovered(level, h, cx);
            });
        })
        .when(!anchor_bottom_above, |d| {
            d.absolute().top(px(top)).left(px(left)).w(px(popup_w))
        })
        .when(anchor_bottom_above, |d| d.relative().w_full())
        .when(use_virtual_list, |d| d.h(px(actual_max_h)))
        .when(!use_virtual_list, |d| d.max_h(px(actual_max_h)))
        .pt(px(8.0))
        .pb(px(14.0))
        .px(px(14.0))
        .rounded(px(12.0))
        .bg(rth.bar())
        .border_1()
        .border_color(if level > 0 {
            with_alpha(rth.accent(), 0.45)
        } else {
            rth.border()
        })
        .shadow(app_th.popover_shadow())
        .font_family(popup_font)
        .map(|mut el| {
            el.style().text.get_or_insert_default().font_fallbacks =
                Some(crate::icons::popup_body_fallbacks(popup_lang));
            el
        })
        .flex()
        .flex_col()
        .when(level < 2, |d| {
            d.on_mouse_move(move |ev: &MouseMoveEvent, _, cx| {
                let pos = ev.position;
                let mods = ev.modifiers;
                app_nested_move.update(cx, |this, cx| {
                    if this.popup_resize_drag.is_some()
                        || this.popup_lookup_off()
                        || !this.dict_engine.modifier.is_held(&mods)
                    {
                        return;
                    }
                    if let Some(hit) = targets_move.hit_popup_gloss(Some(level), pos, false) {
                        this.open_child_popup(
                            hit.level,
                            &hit.text,
                            hit.byte_idx,
                            hit.dict_idx,
                            hit.is_explicit_link,
                            hit.is_example,
                            pos,
                            cx,
                        );
                    }
                });
            })
        })
        .on_mouse_down(MouseButton::Right, {
            let app = app_ent.clone();
            move |ev: &MouseDownEvent, _, cx| {
                app.update(cx, |this, cx| {
                    this.popup_select.menu = Some((level, ev.position));
                    this.notify_dict_popup(cx);
                });
                cx.stop_propagation();
            }
        })
        .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
            let pos = ev.position;
            let mods = ev.modifiers;
            let clicks = ev.click_count;
            app_dismiss.update(cx, |this, cx| {
                if level < 2
                    && this.dict_engine.modifier.is_modifier_held(&mods)
                    && let Some(hit) = targets_down.hit_popup_gloss(Some(level), pos, true)
                {
                    this.open_child_popup(
                        hit.level,
                        &hit.text,
                        hit.byte_idx,
                        hit.dict_idx,
                        hit.is_explicit_link,
                        hit.is_example,
                        pos,
                        cx,
                    );
                    return;
                }
                // Clicking inside a parent popup dismisses any child popups stacked above it.
                if this.popup_children.len() > level {
                    this.popup_children.truncate(level);
                    this.sync_unlisted_inputs(cx);
                    this.notify_dict_popup(cx);
                }
                this.focus_handle.focus(window);
                this.press_popup_text(level, pos, clicks, &targets_down, cx);
            });
            cx.stop_propagation();
        })
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child({
            let chrome_hover = with_alpha(rth.muted(), 0.20);
            let app_cfg = app_ent.clone();
            let app_close = app_ent.clone();
            let tts_active = level == 0 && app.tts.is_active();
            let tts_playing = app.tts.is_playing();
            let app_rep = app_ent.clone();
            let app_tog = app_ent.clone();
            let app_nxt = app_ent.clone();
            let app_jmp = app_ent.clone();
            let jmp_para = source_para_idx;
            let jmp_byte = source_byte_start;
            div()
                .flex_none()
                .w_full()
                .pb(px(2.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.0))
                        .when(tts_active, |row| {
                            row.child(
                                div()
                                    .id("lookup-tts-replay")
                                    .h(px(20.0))
                                    .px(px(6.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(chrome_hover))
                                    .text_size(px(11.0))
                                    .text_color(rth.muted())
                                    .tooltip(tip("Replay current sentence", rth.dark))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |_, _, cx| {
                                        app_rep.update(cx, |this, _| {
                                            this.tts.restart_sentence();
                                        });
                                    })
                                    .child("↻ Replay"),
                            )
                            .child(
                                div()
                                    .id("lookup-tts-toggle")
                                    .h(px(20.0))
                                    .px(px(6.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(chrome_hover))
                                    .text_size(px(11.0))
                                    .text_color(rth.accent())
                                    .tooltip(tip(
                                        if tts_playing { "Pause" } else { "Play" },
                                        rth.dark,
                                    ))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |_, _, cx| {
                                        app_tog.update(cx, |this, cx| {
                                            this.toggle_reader_tts(cx);
                                        });
                                    })
                                    .child(if tts_playing { "⏸" } else { "▶" }),
                            )
                            .child(
                                div()
                                    .id("lookup-tts-next")
                                    .h(px(20.0))
                                    .px(px(6.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(chrome_hover))
                                    .text_size(px(11.0))
                                    .text_color(rth.muted())
                                    .tooltip(tip("Next sentence", rth.dark))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |_, _, cx| {
                                        app_nxt.update(cx, |this, _| {
                                            this.tts.step_sentence(1);
                                        });
                                    })
                                    .child("Next ›"),
                            )
                            .when_some(jmp_para, |r, p_idx| {
                                r.child(
                                    div()
                                        .id("lookup-tts-jump")
                                        .h(px(20.0))
                                        .px(px(6.0))
                                        .rounded(px(5.0))
                                        .flex()
                                        .items_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(move |s| s.bg(chrome_hover))
                                        .text_size(px(11.0))
                                        .text_color(rth.muted())
                                        .tooltip(tip("Jump audio to this sentence", rth.dark))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(move |_, _, cx| {
                                            app_jmp.update(cx, |this, _| {
                                                this.tts.jump_to_sentence(p_idx, jmp_byte);
                                            });
                                        })
                                        .child("Jump here"),
                                )
                            })
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .when(level == 0, |d| {
                            d.child(
                                div()
                                    .id("lookup-pop-settings")
                                    .w(px(22.0))
                                    .h(px(20.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(chrome_hover))
                                    .tooltip(tip("Dictionary popup settings", rth.dark))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |_, _, cx| {
                                        app_cfg.update(cx, |this, cx| {
                                            this.close_all_popups();
                                            this.open_settings(SettingsPage::Dictionary, cx);
                                        });
                                    })
                                    .child(icon(Icon::Gear, 12.0, false, rth.muted())),
                            )
                        })
                        .child(
                            div()
                                .id(("lookup-pop-close", level))
                                .w(px(22.0))
                                .h(px(20.0))
                                .rounded(px(5.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.bg(chrome_hover))
                                .tooltip(tip("Close popup (Esc)", rth.dark))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(move |_, _, cx| {
                                    app_close.update(cx, |this, cx| {
                                        if level == 0 {
                                            this.close_all_popups();
                                        } else {
                                            this.popup_children.truncate(level - 1);
                                        }
                                        this.popup_dismissed_at = Instant::now();
                                        this.notify_dict_popup(cx);
                                        cx.notify();
                                    });
                                })
                                .child(icon(Icon::X, 12.0, false, rth.muted())),
                        ),
                )
        })
        .child(body);

    if level == 0 {
        // Where it is on the screen: a short entry is lower than its place.
        let shown = Rc::new(Cell::new(Bounds::default()));
        let measured = Rc::clone(&shown);
        popup_el = popup_el.child(
            gpui::canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| ())
                .absolute()
                .inset_0(),
        );
        let handle = |id: &'static str, edges: PopupEdges, cursor: CursorStyle| {
            let (app, shown) = (app_ent.clone(), Rc::clone(&shown));
            div().id(id).absolute().cursor(cursor).on_mouse_down(
                MouseButton::Left,
                move |ev: &MouseDownEvent, _, cx| {
                    app.update(cx, |this, _| {
                        this.popup_resize_drag = Some(PopupResizeDrag {
                            start_mouse: ev.position,
                            edges,
                            start_size: [base_w, base_h],
                            start: placement,
                            shown: shown.get(),
                        });
                    });
                    cx.stop_propagation();
                },
            )
        };
        let none = PopupEdges::default();
        let (sideways, upright) = (CursorStyle::ResizeLeftRight, CursorStyle::ResizeUpDown);
        popup_el = popup_el
            .child(
                handle(
                    "lookup-resize-w",
                    PopupEdges { left: true, ..none },
                    sideways,
                )
                .top(px(8.0))
                .bottom(px(8.0))
                .left(px(0.0))
                .w(px(7.0)),
            )
            .child(
                handle(
                    "lookup-resize-e",
                    PopupEdges {
                        right: true,
                        ..none
                    },
                    sideways,
                )
                .top(px(8.0))
                .bottom(px(16.0))
                .right(px(0.0))
                .w(px(7.0)),
            )
            .child(
                handle("lookup-resize-n", PopupEdges { top: true, ..none }, upright)
                    .left(px(8.0))
                    .right(px(8.0))
                    .top(px(0.0))
                    .h(px(7.0)),
            )
            .child(
                handle(
                    "lookup-resize-s",
                    PopupEdges {
                        bottom: true,
                        ..none
                    },
                    upright,
                )
                .left(px(8.0))
                .right(px(16.0))
                .bottom(px(0.0))
                .h(px(7.0)),
            )
            // The corner has a grip that shows it.
            .child(
                handle(
                    "lookup-resize-se",
                    PopupEdges {
                        right: true,
                        bottom: true,
                        ..none
                    },
                    CursorStyle::ResizeUpLeftDownRight,
                )
                .right(px(2.0))
                .bottom(px(2.0))
                .w(px(16.0))
                .h(px(16.0))
                .flex()
                .flex_col()
                .items_end()
                .justify_end()
                .gap(px(2.0))
                .p(px(3.0))
                .child(div().w(px(8.0)).h(px(1.5)).rounded_full().bg(grip_col))
                .child(div().w(px(5.0)).h(px(1.5)).rounded_full().bg(grip_col)),
            );
    }

    if anchor_bottom_above {
        div()
            .absolute()
            .top(px(top))
            .left(px(left))
            .w(px(popup_w))
            .h(px(actual_max_h))
            .flex()
            .flex_col()
            .justify_end()
            .child(popup_el)
            .into_any_element()
    } else {
        popup_el.into_any_element()
    }
}

fn argb_to_hsla(argb: u32) -> Hsla {
    let a = ((argb >> 24) & 0xff) as f32 / 255.0;
    let c = hex(argb & 0x00ff_ffff);
    Hsla { a, ..c }
}

fn blend_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let a_rgb = a.to_rgb();
    let b_rgb = b.to_rgb();
    let mix = |x: f32, y: f32| x + (y - x) * t;
    gpui::rgba(
        (((mix(a_rgb.r, b_rgb.r) * 255.0).round() as u32) << 24)
            | (((mix(a_rgb.g, b_rgb.g) * 255.0).round() as u32) << 16)
            | (((mix(a_rgb.b, b_rgb.b) * 255.0).round() as u32) << 8)
            | ((mix(a_rgb.a, b_rgb.a) * 255.0).round() as u32),
    )
    .into()
}

fn gloss_pill_colors(span: &GlossSpan, rth: &ReaderTheme, app_th: &YeduTheme) -> (Hsla, Hsla) {
    let dark = rth.dark;
    match span.pill {
        GlossPill::Simplified => (
            with_alpha(rth.accent(), if dark { 0.18 } else { 0.12 }),
            rth.accent(),
        ),
        GlossPill::Traditional => (
            with_alpha(app_th.red, if dark { 0.18 } else { 0.12 }),
            app_th.red_ink,
        ),
        GlossPill::Variant => (
            with_alpha(app_th.peach, if dark { 0.18 } else { 0.12 }),
            app_th.peach_ink,
        ),
        GlossPill::PartOfSpeech => (
            with_alpha(rth.text(), if dark { 0.11 } else { 0.08 }),
            rth.subtle(),
        ),
        GlossPill::Number => (
            with_alpha(app_th.peach, if dark { 0.22 } else { 0.16 }),
            app_th.peach_ink,
        ),
        GlossPill::ExampleLabel => (
            with_alpha(app_th.teal, if dark { 0.18 } else { 0.13 }),
            app_th.teal_ink,
        ),
        GlossPill::Meta => (
            with_alpha(rth.text(), if dark { 0.08 } else { 0.06 }),
            rth.text(),
        ),
        GlossPill::Own => {
            let bg = span
                .pill_color
                .map(argb_to_hsla)
                .unwrap_or_else(|| with_alpha(rth.text(), 0.10));
            let fg = span.color.map(argb_to_hsla).unwrap_or_else(|| rth.text());
            (bg, fg)
        }
        GlossPill::None => (Hsla::transparent_black(), rth.text()),
    }
}

fn gloss_span_highlight(
    span: &GlossSpan,
    is_summary: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> HighlightStyle {
    let mut style = HighlightStyle::default();
    if span.pill != GlossPill::None {
        let (bg, fg) = gloss_pill_colors(span, rth, app_th);
        style.background_color = Some(bg);
        style.color = Some(fg);
        if span.bold
            || matches!(
                span.pill,
                GlossPill::Number | GlossPill::Simplified | GlossPill::Traditional
            )
        {
            style.font_weight = Some(FontWeight::SEMIBOLD);
        }
        return style;
    }

    let has_link = span.link.as_deref().is_some_and(|q| !q.trim().is_empty());
    let color = if has_link {
        // A cross-reference, as on Android: accent and underlined.
        style.underline = Some(gpui::UnderlineStyle {
            thickness: px(1.0),
            color: Some(rth.accent()),
            wavy: false,
        });
        Some(rth.accent())
    } else if span.muted {
        Some(rth.subtle())
    } else {
        match span.tone {
            GlossTone::Link => Some(rth.accent()),
            GlossTone::Red => Some(app_th.red_ink),
            GlossTone::Yellow => Some(app_th.yellow_ink),
            GlossTone::Orange => Some(app_th.peach_ink),
            GlossTone::Example => Some(blend_hsla(app_th.teal_ink, rth.subtle(), 0.38)),
            GlossTone::Plain => span
                .color
                .map(argb_to_hsla)
                .or_else(|| is_summary.then(|| rth.accent())),
        }
    };
    style.color = color;
    if span.bold {
        style.font_weight = Some(FontWeight::SEMIBOLD);
    }
    if span.italic {
        style.font_style = Some(FontStyle::Italic);
    }
    style
}

/// Visual Novel Backlog overlay drawer: lists all slides read so far in the
/// current chapter (newest first or chronological with current slide highlighted),
/// click any entry to jump directly to it, or click Play to replay its voice.
fn render_vn_backlog_drawer(
    app: &YeduApp,
    cur_slide: usize,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let total_shown = (cur_slide + 1).min(app.vn_slides_cache.len());
    let slides_arc = Arc::clone(&app.vn_slides_cache);
    let ent_bl = cx.entity().clone();
    let rth_bl = *rth;
    // Virtualized VN backlog: renders only visible rows even on huge chapters.
    let rows = gpui::uniform_list("vn-backlog-scroll", total_shown, move |range, _win, _cx| {
        let mut out = Vec::with_capacity(range.len());
        let hover_bg = with_alpha(rth_bl.accent(), 0.12);
        let play_hover = with_alpha(rth_bl.accent(), 0.22);
        for row_i in range {
            // Most-recent entries at the top
            let idx = total_shown - 1 - row_i;
            let slide = &slides_arc[idx];
            let is_cur = idx == cur_slide;
            let is_dlg = slide.is_dialogue();
            let is_head = slide.is_heading();
            let has_text = slide.text().is_some_and(|t| !t.trim().is_empty());
            let preview = slide.preview_text();
            let ent_jump = ent_bl.clone();
            let ent_play = ent_bl.clone();
            out.push(
                div().w_full().px(px(14.0)).py(px(4.0)).child(
                    div()
                        .id(("vn-bl-row", idx))
                        .flex_none()
                        .relative()
                        .w_full()
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(10.0))
                        .bg(if is_cur {
                            with_alpha(rth_bl.accent(), 0.16)
                        } else {
                            with_alpha(rth_bl.page(), 0.72)
                        })
                        .border_1()
                        .border_color(if is_cur {
                            with_alpha(rth_bl.accent(), 0.48)
                        } else {
                            rth_bl.border()
                        })
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(hover_bg))
                        .flex()
                        .items_start()
                        .justify_between()
                        .gap(px(10.0))
                        .on_click(move |_, _, cx| {
                            ent_jump.update(cx, |this, cx| {
                                this.vn_jump_slide(idx, cx);
                            });
                        })
                        .when(is_dlg, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(px(8.0))
                                    .bottom(px(8.0))
                                    .w(px(3.0))
                                    .rounded_r_full()
                                    .bg(with_alpha(rth_bl.accent(), 0.75)),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(10.5 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if is_cur {
                                            rth_bl.accent()
                                        } else {
                                            rth_bl.muted()
                                        })
                                        .child(if is_cur {
                                            format!("#{} · Current", idx + 1)
                                        } else {
                                            format!("#{}", idx + 1)
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(if is_head { 14.5 } else { 13.5 }))
                                        .line_height(px(21.0))
                                        .font_weight(if is_head {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(rth_bl.text())
                                        .truncate()
                                        .child(preview),
                                ),
                        )
                        .when(has_text, |d| {
                            d.child(
                                div()
                                    .id(("vn-bl-play", idx))
                                    .flex_none()
                                    .w(gpui::rems(26.0 / 16.0))
                                    .h(gpui::rems(26.0 / 16.0))
                                    .rounded(px(6.0))
                                    .bg(with_alpha(rth_bl.desk(), 0.6))
                                    .border_1()
                                    .border_color(rth_bl.border())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(play_hover))
                                    .tooltip(tip("Replay voice for this line", rth_bl.dark))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |_, _, cx| {
                                        ent_play.update(cx, |this, cx| {
                                            this.vn_speak_slide_idx(idx, cx);
                                        });
                                    })
                                    .child(icon(Icon::Play, 12.0, false, rth_bl.accent())),
                            )
                        }),
                ),
            );
        }
        out
    })
    .flex_1()
    .min_h_0()
    .w_full()
    .py(px(10.0));

    div()
        .id("vn-backlog-scrim")
        .occlude()
        .absolute()
        .inset_0()
        .bg(app_th.scrim)
        .flex()
        .items_center()
        .justify_center()
        .p(px(28.0))
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(|this, _, _, cx| {
            this.vn_backlog_open = false;
            cx.notify();
        }))
        .child(
            div()
                .id("vn-backlog-panel")
                .w(px(640.0))
                .max_w_full()
                .h(px(560.0))
                .max_h_full()
                .rounded(px(14.0))
                .bg(rth.bar())
                .border_1()
                .border_color(rth.border())
                .shadow(app_th.popover_shadow())
                .overflow_hidden()
                .flex()
                .flex_col()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .px(px(18.0))
                        .py(px(12.0))
                        .border_b_1()
                        .border_color(rth.border())
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_baseline()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(gpui::rems(14.5 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rth.text())
                                        .child("Backlog"),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(rth.muted())
                                        .child(format!(
                                            "{total_shown} {} · click any line to jump",
                                            if total_shown == 1 { "line" } else { "lines" }
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id("vn-bl-close")
                                .flex_shrink_0()
                                .w(app_th.sz(26.0))
                                .h(app_th.sz(26.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vn_backlog_open = false;
                                    cx.notify();
                                }))
                                .child(icon(Icon::X, 15.0, false, rth.subtle())),
                        ),
                )
                .child(rows)
                .with_animation("vn-backlog-enter", motion::snappy(reduce), |el, t| {
                    el.opacity(t)
                }),
        )
}

fn erf_approx(x: f32) -> f32 {
    let sign = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let y = 1.0
        - (((((1.0614054 * t - 1.453152) * t) + 1.4214137) * t - 0.28449674) * t + 0.2548296)
            * t
            * (-x * x).exp();
    sign * y
}

fn gaussian_box(t: f32, a: f32, sigma: f32) -> f32 {
    let s = sigma * std::f32::consts::SQRT_2;
    let raw = 0.5 * (erf_approx((t - a) / s) - erf_approx((t - (1.0 - a)) / s));
    let edge = (t.min(1.0 - t) / 0.08).clamp(0.0, 1.0);
    let smooth_edge = edge * edge * (3.0 - 2.0 * edge);
    (raw * smooth_edge).max(0.0)
}

const SPOILER_WEIGHT_LEVELS: [f32; 5] = [0.68, 0.76, 0.84, 0.92, 1.00];

fn is_spoiler_space(ch: char) -> bool {
    ch == ' ' || ch == '\u{3000}' || ch.is_whitespace()
}

/// Deterministic per-word visual density weight in `[0.68, 1.00]` (matches Android `SpoilerBlur.wordWeight`).
fn spoiler_word_weight_chars(chars: impl IntoIterator<Item = char>) -> f32 {
    let mut h = 0u32;
    let mut dense = 0usize;
    for ch in chars {
        h = h.wrapping_mul(31).wrapping_add(ch as u32);
        if ch.is_alphanumeric() {
            dense += 1;
        }
    }
    let len_bias = (dense.min(7) as f32 / 7.0) * 0.14;
    let jitter = ((h % 11) as f32 / 10.0) * 0.18;
    (0.68 + len_bias + jitter).min(1.0)
}

fn spoiler_weight_bucket_chars(chars: impl IntoIterator<Item = char>) -> u8 {
    let w = spoiler_word_weight_chars(chars);
    let t = ((w - 0.68) / 0.32).clamp(0.0, 1.0);
    (t * (SPOILER_WEIGHT_LEVELS.len() - 1) as f32).round() as u8
}

/// Cached Gaussian-feathered blur cloud (`RenderImage` in BGRA byte order) tinted to the
/// active reader theme's muted ink colour. Horizontal clouds are 64×32 (tighter vertical
/// taper, wider horizontal core); vertical clouds are transposed 32×64.
fn spoiler_blur_image(rgb: u32, dark: bool, vertical: bool, bucket: u8) -> Arc<gpui::RenderImage> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    let bucket = bucket.min((SPOILER_WEIGHT_LEVELS.len() - 1) as u8);
    type BlurMap = HashMap<(u32, bool, bool, u8), Arc<gpui::RenderImage>>;
    static CACHE: OnceLock<Mutex<BlurMap>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(g) = cache.lock()
        && let Some(hit) = g.get(&(rgb, dark, vertical, bucket))
    {
        return hit.clone();
    }

    let (w, h) = if vertical {
        (32usize, 64usize)
    } else {
        (64usize, 32usize)
    };
    let (ax, sx, ay, sy) = if vertical {
        (0.30, 0.145, 0.24, 0.11)
    } else {
        (0.24, 0.11, 0.30, 0.145)
    };
    let mut vals = vec![0.0f32; w * h];
    let mut peak = 0.0f32;
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let gy = gaussian_box(v, ay, sy);
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let gx = gaussian_box(u, ax, sx);
            let val = gx * gy;
            vals[y * w + x] = val;
            peak = peak.max(val);
        }
    }
    let scale = if peak > 0.0 { 1.0 / peak } else { 1.0 };
    let base_alpha = if dark { 0.44 } else { 0.38 };
    let max_alpha = (base_alpha * SPOILER_WEIGHT_LEVELS[bucket as usize]).clamp(0.12, 0.72);
    let r = ((rgb >> 16) & 0xff) as u8;
    let g = ((rgb >> 8) & 0xff) as u8;
    let b = (rgb & 0xff) as u8;

    let mut rgba = image::RgbaImage::new(w as u32, h as u32);
    for y in 0..h {
        for x in 0..w {
            let a = (vals[y * w + x] * scale * max_alpha * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8;
            // GPUI RenderImage expects BGRA byte order
            rgba.put_pixel(x as u32, y as u32, image::Rgba([b, g, r, a]));
        }
    }
    let render_img = Arc::new(gpui::RenderImage::new(vec![image::Frame::new(rgba)]));
    if let Ok(mut guard) = cache.lock() {
        guard.insert((rgb, dark, vertical, bucket), render_img.clone());
    }
    render_img
}

#[derive(Clone, Copy, Debug)]
struct SpoilerBlob {
    rect: Bounds<Pixels>,
    bucket: u8,
}

/// Compute exact word-aligned Gaussian cloud rectangles for one horizontal wrapped visual line,
/// using the shaped line's actual glyph X positions so the blurred silhouette matches the
/// revealed text's exact words, ascenders, descenders, and line lengths.
fn spoiler_horizontal_blobs(
    line_text: &str,
    mut x_at: impl FnMut(usize) -> f32,
    origin_x: f32,
    max_x: f32,
    baseline_y: f32,
    font_size: f32,
) -> Vec<SpoilerBlob> {
    let mut out = Vec::new();
    let len = line_text.len();
    if len == 0 || font_size <= 0.5 {
        return out;
    }
    let pad_x = font_size * 0.45;
    let pad_y = font_size * 0.42;
    let mut i = 0usize;
    while i < len {
        while i < len {
            let ch = line_text[i..].chars().next().unwrap();
            if !is_spoiler_space(ch) {
                break;
            }
            i += ch.len_utf8();
        }
        if i >= len {
            break;
        }
        let word_start = i;
        while i < len {
            let ch = line_text[i..].chars().next().unwrap();
            if is_spoiler_space(ch) {
                break;
            }
            i += ch.len_utf8();
        }
        let word_end = i;

        let mut s = word_start;
        while s < word_end {
            let first_ch = line_text[s..].chars().next().unwrap();
            let mut e = s + first_ch.len_utf8();
            let xs = x_at(s);
            while e < word_end && (x_at(e) - xs) < font_size * 1.9 {
                let next_ch = line_text[e..].chars().next().unwrap();
                e += next_ch.len_utf8();
            }
            if e < word_end {
                let tail_ch = line_text[e..].chars().next().unwrap();
                if e + tail_ch.len_utf8() >= word_end {
                    e = word_end;
                }
            }
            let x0 = origin_x + xs;
            let x1 = (origin_x + x_at(e)).min(max_x);
            if x1 > x0 {
                let chunk = &line_text[s..e];
                let mut has_tall = false;
                let mut has_desc = false;
                for ch in chunk.chars() {
                    if !has_tall
                        && (ch.is_uppercase()
                            || matches!(ch, 'b' | 'd' | 'f' | 'h' | 'k' | 'l' | 't'))
                    {
                        has_tall = true;
                    }
                    if !has_desc && matches!(ch, 'g' | 'j' | 'p' | 'q' | 'y') {
                        has_desc = true;
                    }
                    if has_tall && has_desc {
                        break;
                    }
                }
                let y0 = baseline_y - font_size * if has_tall { 0.68 } else { 0.54 };
                let y1 = baseline_y + font_size * if has_desc { 0.14 } else { 0.02 };
                out.push(SpoilerBlob {
                    rect: Bounds::new(
                        point(px(x0 - pad_x), px(y0 - pad_y)),
                        size(px((x1 - x0) + pad_x * 2.0), px((y1 - y0) + pad_y * 2.0)),
                    ),
                    bucket: spoiler_weight_bucket_chars(chunk.chars()),
                });
            }
            s = e;
        }
    }
    out
}

/// Compute exact word-aligned vertical Gaussian cloud rectangles for unrevealed spoiler runs
/// inside a single vertical column.
#[allow(clippy::too_many_arguments)]
fn spoiler_vertical_blobs(
    col: &[VCellBase],
    col_x: f32,
    top_edge: f32,
    cell_w: f32,
    cell_h: f32,
    row_step: f32,
    font_size: f32,
    revealed: &std::collections::HashSet<usize>,
) -> Vec<SpoilerBlob> {
    let mut out = Vec::new();
    if col.is_empty() || font_size <= 0.5 {
        return out;
    }
    let is_hidden = |c: &VCellBase| c.spoiler && !revealed.contains(&c.para_idx);
    let center_x = col_x + cell_w * 0.5;
    let vertical_half = font_size * 0.30;
    let pad_x = font_size * 0.42;
    let pad_y = font_size * 0.45;
    let n = col.len();
    let mut i = 0usize;
    while i < n {
        while i < n && (!is_hidden(&col[i]) || is_spoiler_space(col[i].ch)) {
            i += 1;
        }
        if i >= n {
            break;
        }
        let para_idx = col[i].para_idx;
        let word_start = i;
        while i < n
            && col[i].para_idx == para_idx
            && is_hidden(&col[i])
            && !is_spoiler_space(col[i].ch)
        {
            i += 1;
        }
        let word_end = i;

        let mut s = word_start;
        while s < word_end {
            let y0 = top_edge + col[s].pos * row_step;
            let mut e = s + 1;
            while e < word_end {
                let prev_bottom =
                    top_edge + col[e - 1].pos * row_step + col[e - 1].box_h(row_step, cell_h);
                if prev_bottom - y0 >= font_size * 1.9 {
                    break;
                }
                e += 1;
            }
            if e + 1 == word_end {
                e = word_end;
            }
            let y1 = top_edge + col[e - 1].pos * row_step + col[e - 1].box_h(row_step, cell_h);
            if y1 > y0 {
                out.push(SpoilerBlob {
                    rect: Bounds::new(
                        point(px(center_x - vertical_half - pad_x), px(y0 - pad_y)),
                        size(
                            px((vertical_half + pad_x) * 2.0),
                            px((y1 - y0) + pad_y * 2.0),
                        ),
                    ),
                    bucket: spoiler_weight_bucket_chars(col[s..e].iter().map(|c| c.ch)),
                });
            }
            s = e;
        }
    }
    out
}

/// Custom GPUI element for spoiler translation paragraphs (e.g. DuChinese English).
/// Shapes and wraps the actual text once so the hidden Gaussian blur silhouette occupies
/// the exact same height, line count, and word bounds as the revealed text (zero layout shift).
struct SpoilerTranslationElement {
    text: SharedString,
    revealed: bool,
    font_size: f32,
    line_height: f32,
    lang: Lang,
    text_color: Hsla,
    blur_rgb: u32,
    dark: bool,
}

impl SpoilerTranslationElement {
    fn shape_lines(
        text: &SharedString,
        font_size: f32,
        lang: Lang,
        color: Hsla,
        wrap_width: Pixels,
        window: &mut Window,
    ) -> Vec<gpui::WrappedLine> {
        if text.is_empty() {
            return Vec::new();
        }
        let mut f = font(SharedString::from(FONT_UI));
        f.fallbacks = Some(crate::icons::cjk_fallbacks(lang));
        let run = gpui::TextRun {
            len: text.len(),
            font: f,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_text(text.clone(), px(font_size), &[run], Some(wrap_width), None)
            .map(|sv| sv.into_vec())
            .unwrap_or_default()
    }
}

impl IntoElement for SpoilerTranslationElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SpoilerTranslationElement {
    type RequestLayoutState = ();
    type PrepaintState = Vec<gpui::WrappedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let text = self.text.clone();
        let font_size = self.font_size;
        let line_height = self.line_height;
        let lang = self.lang;
        let color = self.text_color;
        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();
        let layout_id =
            window.request_measured_layout(style, move |known, available, window, _| {
                let wrap_w = match known.width {
                    Some(w) => w,
                    None => match available.width {
                        AvailableSpace::Definite(w) => w,
                        AvailableSpace::MinContent => px(120.0),
                        AvailableSpace::MaxContent => px(640.0),
                    },
                }
                .max(px(40.0));
                let lh = px(line_height);
                let lines = Self::shape_lines(&text, font_size, lang, color, wrap_w, window);
                let total_h = lines
                    .iter()
                    .fold(px(0.0), |acc, wl| acc + wl.size(lh).height)
                    .max(lh);
                size(wrap_w, total_h)
            });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        Self::shape_lines(
            &self.text,
            self.font_size,
            self.lang,
            self.text_color,
            bounds.size.width.max(px(40.0)),
            window,
        )
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        lines: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let lh = px(self.line_height);
        let mut y = bounds.origin.y;
        for wl in lines.iter() {
            if self.revealed {
                let _ = wl.paint(
                    point(bounds.origin.x, y),
                    lh,
                    gpui::TextAlign::Left,
                    Some(bounds),
                    window,
                    cx,
                );
            } else {
                let padding_top =
                    (self.line_height - f32::from(wl.ascent()) - f32::from(wl.descent())) * 0.5;
                let baseline_offset = padding_top + f32::from(wl.ascent());
                let origin_x = f32::from(bounds.origin.x);
                let max_x = f32::from(bounds.right());
                let text = wl.text.as_ref();
                let wrap_count = wl.wrap_boundaries.len();
                for vi in 0..=wrap_count {
                    let (seg_start, seg_start_x) = if vi == 0 {
                        (0usize, 0.0f32)
                    } else {
                        let b = wl.wrap_boundaries[vi - 1];
                        let g = &wl.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix];
                        (g.index.min(text.len()), f32::from(g.position.x))
                    };
                    let seg_end = if vi < wrap_count {
                        let b = wl.wrap_boundaries[vi];
                        let g = &wl.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix];
                        g.index.clamp(seg_start, text.len())
                    } else {
                        text.len()
                    };
                    if seg_end <= seg_start
                        || !text.is_char_boundary(seg_start)
                        || !text.is_char_boundary(seg_end)
                    {
                        continue;
                    }
                    let line_baseline_y =
                        f32::from(y) + vi as f32 * self.line_height + baseline_offset;
                    for blob in spoiler_horizontal_blobs(
                        &text[seg_start..seg_end],
                        |local_idx| {
                            f32::from(wl.unwrapped_layout.x_for_index(seg_start + local_idx))
                                - seg_start_x
                        },
                        origin_x,
                        max_x,
                        line_baseline_y,
                        self.font_size,
                    ) {
                        let tex = spoiler_blur_image(self.blur_rgb, self.dark, false, blob.bucket);
                        let _ =
                            window.paint_image(blob.rect, gpui::Corners::default(), tex, 0, false);
                    }
                }
            }
            y += wl.size(lh).height;
        }
    }
}

/// Render a spoiler translation paragraph (e.g. DuChinese English translations):
/// blurred soft Gaussian clouds matching the exact shaped text geometry when hidden,
/// clean regular sans-serif when revealed, toggling cleanly on click with zero layout shift.
#[allow(clippy::too_many_arguments)]
fn render_spoiler_translation(
    id: impl Into<ElementId>,
    text: &str,
    revealed: bool,
    trans_size: f32,
    lang: Lang,
    stop_prop: bool,
    ch_idx: usize,
    p_idx: usize,
    rth: &ReaderTheme,
    entity: Entity<YeduApp>,
) -> Stateful<Div> {
    let trans_lh = (trans_size * 1.52).round();
    let mut el = div()
        .id(id)
        .w_full()
        .py(px(2.0))
        .cursor(CursorStyle::PointingHand)
        .tooltip(tip(
            if revealed {
                "Click to hide translation"
            } else {
                "Click to reveal translation"
            },
            rth.dark,
        ))
        .on_click(move |_, _, cx| {
            entity.update(cx, |this, cx| {
                let key = (ch_idx, p_idx);
                if !this.reader_revealed_spoilers.remove(&key) {
                    this.reader_revealed_spoilers.insert(key);
                }
                cx.notify();
            });
        });

    if stop_prop {
        el = el
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }

    let body = SpoilerTranslationElement {
        text: SharedString::from(text.to_owned()),
        revealed,
        font_size: trans_size,
        line_height: trans_lh,
        lang,
        text_color: rth.subtle(),
        blur_rgb: rth.muted,
        dark: rth.dark,
    };

    if revealed {
        el.child(body)
    } else {
        el.child(
            div()
                .w_full()
                .opacity(0.92)
                .hover(|s| s.opacity(1.0))
                .child(body),
        )
    }
}

fn render_end_of_book_banner(
    btn_id: &'static str,
    book_already_read: bool,
    rth: &ReaderTheme,
    top_margin: f32,
    on_finish: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    div()
        .when(top_margin > 0.0, |d| d.mt(px(top_margin)))
        .p(px(14.0))
        .rounded(px(10.0))
        .bg(with_alpha(rth.accent(), if rth.dark { 0.14 } else { 0.10 }))
        .border_1()
        .border_color(with_alpha(rth.accent(), 0.35))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(gpui::rems(13.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .child("End of Book"),
                )
                .child(
                    div()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(rth.subtle())
                        .child(if book_already_read {
                            "Marked finished in your reading history."
                        } else {
                            "Record completion and update your reading stats."
                        }),
                ),
        )
        .child(
            div()
                .id(btn_id)
                .px(px(12.0))
                .py(px(6.0))
                .rounded(px(7.0))
                .bg(rth.accent())
                .cursor(CursorStyle::PointingHand)
                .text_size(gpui::rems(12.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if rth.dark {
                    hex(0x11111b)
                } else {
                    hex(0xffffff)
                })
                .on_click(on_finish)
                .child(if book_already_read {
                    "Finished ✓"
                } else {
                    "Mark Finished ✓"
                }),
        )
}

#[cfg(test)]
mod ruby_tests {
    use super::{RubyRun, RubySpan, place_ruby, ruby_in_slice, ruby_size, split_ruby};

    #[test]
    fn ruby_follows_a_paragraph_split_across_pages() {
        let spans = vec![
            RubySpan {
                bytes: 3..9,
                text: "ab".into(),
                generated: false,
            },
            RubySpan {
                bytes: 12..15,
                text: "c".into(),
                generated: false,
            },
        ];
        // The page shows bytes 6..20: the first base is cut, the second kept.
        let got = ruby_in_slice(&spans, 6, 14);
        assert_eq!(got[0].bytes, 0..3);
        assert_eq!(got[1].bytes, 6..9);
        assert!(ruby_in_slice(&spans, 15, 5).is_empty());
    }

    #[test]
    fn mono_ruby_sits_by_its_own_base_and_never_collides() {
        let run = |b0: f32, n: usize| RubyRun::kana(b0, b0 + 20.0, vec![10.0; n]);
        // 小柳奈 (20 px each) with こ / やなぎ / な: こ and な centred, やなぎ
        // centred on 柳 and just touching its neighbours.
        let got = place_ruby(&[run(0.0, 1), run(20.0, 3), run(40.0, 1)], 0.0, 200.0);
        assert_eq!(got, vec![vec![5.0], vec![15.0, 25.0, 35.0], vec![45.0]]);
        // A long reading next to another pushes it along instead of overlapping.
        let got = place_ruby(&[run(0.0, 3), run(20.0, 3)], 0.0, 200.0);
        assert_eq!(got, vec![vec![0.0, 10.0, 20.0], vec![30.0, 40.0, 50.0]]);
        // At the end of the room it is pushed back instead.
        let got = place_ruby(&[run(0.0, 1), run(20.0, 4)], 0.0, 40.0);
        assert_eq!(got[1], vec![0.0, 10.0, 20.0, 30.0]);
        // A short reading over a long base is spread 1:2:1.
        let wide = RubyRun::kana(0.0, 60.0, vec![10.0; 2]);
        assert_eq!(place_ruby(&[wide], 0.0, 100.0), vec![vec![10.0, 40.0]]);
    }

    #[test]
    fn ruby_breaks_with_its_base_and_never_outgrows_the_gap() {
        assert_eq!(split_ruby("がらすど", &[30.0, 10.0]), ["がらす", "ど"]);
        assert_eq!(split_ruby("あ", &[10.0, 10.0]).concat(), "あ");
        assert_eq!(ruby_size(20.0, 16.0), Some(10.0));
        assert_eq!(ruby_size(20.0, 10.0), Some(8.0));
        assert_eq!(ruby_size(20.0, 6.0), None);
    }

    /// Japanese vertical columns follow the book: own indent, 字下げ on every
    /// column, 地付き flush to the foot, headings, page breaks.
    #[test]
    fn japanese_vertical_columns_follow_the_book() {
        use super::{VERT_HEADING, WordHighlightMode, cached_vertical_columns};
        use crate::store::{ChapterBlock, ChapterView, ParaAlign, ParaLayout};
        use hanstat_reading_core::lang::Lang;
        let para = |i: usize| ChapterBlock::Paragraph {
            para_idx: i,
            uncounted: false,
            spoiler: false,
        };
        let ch = ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: "一".into(),
            page_header: None,
            paragraphs: vec![
                "その日は雨。".into(),
                "引用の文がずっと続いていきます。".into(),
                "山田".into(),
            ],
            layout: vec![
                ParaLayout {
                    indent_em: 1.0,
                    own_indent: true,
                    ..Default::default()
                },
                ParaLayout {
                    start_em: 2.0,
                    ..Default::default()
                },
                ParaLayout {
                    align: ParaAlign::End,
                    ..Default::default()
                },
            ],
            page_breaks: vec![3],
            has_indents: true,
            blocks: vec![
                ChapterBlock::Heading {
                    text: "一".into(),
                    uncounted: false,
                    start_em: 0.0,
                },
                para(0),
                para(1),
                para(2),
            ],
            char_count: 0,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            ..Default::default()
        };
        let names = std::collections::HashSet::new();
        let cols = cached_vertical_columns(
            "test-vertical-layout",
            0,
            &ch,
            12,
            4,
            None,
            &names,
            WordHighlightMode::Off,
            Lang::Ja,
            true,
            super::VerticalTypo::default(),
        );
        let text = |c: &[super::VCellBase]| c.iter().map(|c| c.ch).collect::<String>();
        // Heading three cells down, then a blank column.
        assert_eq!(text(&cols[0]), "\u{3000}\u{3000}\u{3000}一");
        assert!(cols[0].iter().all(|c| c.para_idx == VERT_HEADING));
        assert!(cols[1].is_empty());
        assert_eq!(text(&cols[2]), "\u{3000}その日は雨。");
        // 字下げ: two cells down on every column (10 letters fit in 12 - 2),
        // the first justified to the foot.
        assert_eq!(text(&cols[3]), "引用の文がずっと続い");
        assert_eq!(cols[3][0].pos, 2.0);
        assert_eq!(text(&cols[4]), "ていきます。");
        assert_eq!(cols[4][0].pos, 2.0);
        // The page break: 地付き starts the next page (4 columns a page), flush to the foot.
        assert!(cols[5..8].iter().all(Vec::is_empty));
        assert_eq!(cols.len(), 9);
        // 地付き: flush to the foot of a 12-cell column.
        assert_eq!(text(&cols[8]), "山田");
        assert_eq!(cols[8][0].pos, 10.0);
    }

    /// JLREQ vertical setting: 。」 and 」「 take a cell and a half, columns
    /// are filled by width and justified to the foot, short half-width
    /// numbers and !? are set across in one cell.
    #[test]
    fn japanese_columns_compress_justify_and_combine() {
        use super::{ParaAlign, VCellBase, VerticalTypo, compose_columns, tcy_runs};
        let cells = |s: &str| -> Vec<VCellBase> {
            s.char_indices()
                .map(|(b, c)| VCellBase::new(0, Some(b), c, None))
                .collect()
        };
        let set = |s: &str, cap: f32, keep: &[std::ops::Range<usize>]| {
            compose_columns(
                &cells(s),
                cap,
                0.0,
                0.0,
                ParaAlign::Start,
                hanstat_reading_core::lang::Lang::Ja,
                VerticalTypo::default(),
                keep,
            )
        };
        let lens = |cols: &[Vec<VCellBase>]| cols.iter().map(Vec::len).collect::<Vec<_>>();
        let c = set("言った。」「本当", 20.0, &[]);
        let adv: Vec<f32> = c[0].iter().map(|c| c.adv).collect();
        assert_eq!(adv, [1.0, 1.0, 1.0, 0.5, 0.5, 1.0, 1.0, 1.0]);
        let c = set("「『本』」", 20.0, &[]);
        assert_eq!((c[0][1].adv, c[0][1].shift), (0.5, 0.5));
        assert_eq!(c[0][3].adv, 0.5);

        // 6.5 cells of room: the half 。 lets seven characters in.
        assert_eq!(lens(&set("あいう。」えお", 6.5, &[])), [7]);
        // Kinsoku: 。 never starts a column.
        assert_eq!(lens(&set("あいうえお。か", 5.0, &[])), [4, 3]);
        // A ruby base (かきく) moves to the next column whole.
        assert_eq!(
            lens(&set("あいうえかきくけ", 6.0, std::slice::from_ref(&(4..7)))),
            [4, 4]
        );
        // An opening bracket heading a turned column drops its blank half.
        let c = set("あいうえお「かきく」", 5.0, &[]);
        assert_eq!((c[1][0].ch, c[1][0].shift), ('「', 0.5));

        let t = "午後5時と12時、2024年に!?と!";
        let runs: Vec<&str> = tcy_runs(t, &[]).iter().map(|r| &t[r.clone()]).collect();
        assert_eq!(runs, ["12", "!?"]);
        let own = t.find('5').unwrap();
        let runs: Vec<&str> = tcy_runs(t, std::slice::from_ref(&(own..own + 1)))
            .iter()
            .map(|r| &t[r.clone()])
            .collect();
        assert_eq!(runs, ["5", "12", "!?"]);
    }

    /// Latin runs are set sideways at their own advances with a quarter cell
    /// off the ideographs around them; one letter alone and short numbers
    /// stay upright.
    #[test]
    fn latin_runs_set_sideways() {
        use super::{ParaAlign, VCellBase, VerticalTypo, compose_columns, upright_and_sideways};
        let para = "用Python写，A级12号";
        let raw: Vec<VCellBase> = para
            .char_indices()
            .map(|(b, c)| VCellBase::new(0, Some(b), c, None))
            .collect();
        let body = upright_and_sideways(raw, para, &[]);
        let side: String = body.iter().filter(|c| c.sideways).map(|c| c.ch).collect();
        assert_eq!(side, "Python");
        assert!(body.iter().any(|c| c.tcy.as_deref() == Some("12")));
        let cols = compose_columns(
            &body,
            40.0,
            0.0,
            0.0,
            ParaAlign::Start,
            hanstat_reading_core::lang::Lang::Zh,
            VerticalTypo::default(),
            &[],
        );
        let col = &cols[0];
        let p = col.iter().position(|c| c.ch == 'P').unwrap();
        // 用 takes a cell, then a quarter cell, then half-cell letters.
        assert!((col[p].pos - 1.25).abs() < 1e-4, "{}", col[p].pos);
        assert!((col[p].adv - 0.5).abs() < 1e-4);
        let n = col.iter().position(|c| c.ch == 'n').unwrap();
        assert!((col[n + 1].pos - (col[n].pos + 0.5 + 0.25)).abs() < 1e-4);
    }

    #[test]
    fn japanese_columns_reach_the_foot() {
        use super::{WordHighlightMode, cached_vertical_columns};
        use crate::store::{ChapterBlock, ChapterView};
        use hanstat_reading_core::lang::Lang;
        let ch = ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: "一".into(),
            page_header: None,
            // Kinsoku pulls the first column back to 9 cells of 10.
            paragraphs: vec!["あいうえおかきくけこ。さしすせそ".into()],
            layout: Vec::new(),
            page_breaks: Vec::new(),
            has_indents: true,
            blocks: vec![ChapterBlock::Paragraph {
                para_idx: 0,
                uncounted: false,
                spoiler: false,
            }],
            char_count: 0,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            ..Default::default()
        };
        let names = std::collections::HashSet::new();
        let cols = cached_vertical_columns(
            "test-vertical-justify",
            0,
            &ch,
            10,
            8,
            None,
            &names,
            WordHighlightMode::Off,
            Lang::Ja,
            true,
            super::VerticalTypo::default(),
        );
        let first = &cols[0];
        let end = first.last().map(|c| c.pos + c.adv).unwrap();
        assert!((end - 10.0).abs() < 1e-3, "justified to the foot: {end}");
        // The last column is not justified.
        let last = cols.last().unwrap();
        assert_eq!(last.last().map(|c| c.pos + c.adv), Some(last.len() as f32));
    }

    /// JLREQ audit over the Japanese test books (plan §6.7), in Vert at three
    /// column lengths: no column starts with a closing mark or ends with an
    /// opening one, no ruby base splits, and the widest justification gap.
    /// `cargo test --bin hanstat japanese_books_audit -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn japanese_books_audit() {
        use super::{VERT_HEADING, WordHighlightMode, cached_vertical_columns};
        use crate::typography::{NO_END, NO_START};
        let dir = std::path::Path::new(r"C:\Users\CaoCao\Downloads\Temp\JapaneseBooks");
        let names = std::collections::HashSet::new();
        let mut books = 0;
        for path in std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
        {
            let Some((mut open, ..)) = crate::store::load_open_book_blocking(
                &path,
                Some(&format!("audit-{books}")),
                None,
                false,
            )
            .ok() else {
                continue;
            };
            if !open.lang.is_ja() {
                continue;
            }
            books += 1;
            for col_chars in [14usize, 24, 40] {
                let (mut cols_n, mut bad_start, mut bad_end, mut split_ruby) = (0, 0, 0, 0);
                let mut widest = 0.0f32;
                for ci in 0..open.chapters.len() {
                    open.ensure_chapter_loaded(ci);
                    let ch = &open.chapters[ci];
                    let cols = cached_vertical_columns(
                        &format!("audit-{books}-{col_chars}"),
                        ci,
                        ch,
                        col_chars,
                        10,
                        None,
                        &names,
                        WordHighlightMode::Off,
                        open.lang,
                        true,
                        super::VerticalTypo::default(),
                    );
                    let text_cols: Vec<_> = cols
                        .iter()
                        .filter(|c| c.iter().any(|x| x.byte_off.is_some()))
                        .collect();
                    cols_n += text_cols.len();
                    for w in text_cols.windows(2) {
                        let (a, b) = (w[0], w[1]);
                        let (Some(last), Some(first)) = (
                            a.iter().rev().find(|x| x.byte_off.is_some()),
                            b.iter().find(|x| x.byte_off.is_some()),
                        ) else {
                            continue;
                        };
                        // Only turned lines of one paragraph, and not inside a
                        // leader run longer than a column.
                        if last.para_idx != first.para_idx
                            || last.para_idx == VERT_HEADING
                            || (last.ch == first.ch && matches!(last.ch, '…' | '‥' | '―' | '—'))
                        {
                            continue;
                        }
                        if first.tcy.is_none() && NO_START.contains(first.ch) {
                            bad_start += 1;
                            let t = |c: &Vec<super::VCellBase>| {
                                c.iter().map(|x| x.ch).collect::<String>()
                            };
                            eprintln!("  bad start: {} | {}", t(a), t(b));
                        }
                        if last.tcy.is_none() && NO_END.contains(last.ch) {
                            let t = |c: &Vec<super::VCellBase>| {
                                c.iter().map(|x| x.ch).collect::<String>()
                            };
                            eprintln!("  bad end: {} | {}", t(a), t(b));
                        }
                        if last.tcy.is_none() && NO_END.contains(last.ch) {
                            bad_end += 1;
                        }
                        let cut = first.byte_off.unwrap();
                        let lay = ch.layout_of(first.para_idx);
                        let cap = col_chars as f32 - lay.start_em.round() - lay.end_em.round();
                        let para = &ch.paragraphs[first.para_idx];
                        // Bases longer than half a column may split.
                        if lay.ruby.iter().any(|r| {
                            r.bytes.start < cut
                                && cut < r.bytes.end
                                && para[r.bytes.start..r.bytes.end].chars().count() as f32
                                    <= cap / 2.0
                        }) {
                            split_ruby += 1;
                        }
                    }
                    for c in cols.iter() {
                        for w in c.windows(2) {
                            if w[0].para_idx == w[1].para_idx {
                                widest = widest.max(w[1].pos - w[0].pos - w[0].adv);
                            }
                        }
                    }
                }
                eprintln!(
                    "{} @{col_chars}: {cols_n} columns, bad starts {bad_start}, bad ends {bad_end}, split ruby {split_ruby}, widest gap {widest:.3} em",
                    path.file_name().unwrap().to_string_lossy()
                );
                assert_eq!((bad_start, bad_end, split_ruby), (0, 0, 0));
            }
        }
        assert!(books > 0);
    }

    #[test]
    fn vertical_highlight_rects_merge_whole_word_per_column() {
        use super::{VCellBase, VerticalPageElement};
        use gpui::{Bounds, point, px, size};

        let make_col = |chars: &[(usize, char)]| -> Vec<VCellBase> {
            chars
                .iter()
                .enumerate()
                .map(|(i, &(byte_off, ch))| {
                    let mut c = VCellBase::new(0, Some(byte_off), ch, None);
                    c.pos = i as f32;
                    c.adv = 1.0;
                    c
                })
                .collect()
        };

        // 「昨日」 across column 0 ("「昨日"), plus wrapped word across col 0 -> col 1.
        let cols = vec![
            make_col(&[(0, '「'), (3, '昨'), (6, '日'), (9, '彼')]),
            make_col(&[(12, 'が'), (15, '来')]),
        ];
        let bounds = Bounds::new(point(px(100.0), px(60.0)), size(px(800.0), px(600.0)));
        let fs = 24.0;
        let lh = 1.7;
        let ms = 1.0;
        let (_cell_w, cell_h, row_step, _col_gap) = VerticalPageElement::cell_metrics(fs, lh);

        // Whole word "昨日" (bytes 3..9) in one column merges into ONE rect bridging the row gap.
        let rects = VerticalPageElement::highlight_rects(
            &cols,
            &(0..2),
            bounds,
            fs,
            lh,
            ms,
            0,
            std::slice::from_ref(&(3..9)),
        );
        assert_eq!(rects.len(), 1);
        let expected_h = row_step + cell_h;
        assert!((f32::from(rects[0].size.height) - expected_h).abs() < 0.01);

        // Word wrapping across col 0 ("彼", 9..12) and col 1 ("が", 12..15) yields 2 rects
        // in reading order (col 0 right of col 1).
        let wrapped = VerticalPageElement::highlight_rects(
            &cols,
            &(0..2),
            bounds,
            fs,
            lh,
            ms,
            0,
            std::slice::from_ref(&(9..15)),
        );
        assert_eq!(wrapped.len(), 2);
        assert!(wrapped[0].origin.x > wrapped[1].origin.x);

        // Disjoint separable-verb ranges stay distinct rectangles.
        let split = VerticalPageElement::highlight_rects(
            &cols,
            &(0..2),
            bounds,
            fs,
            lh,
            ms,
            0,
            &[3..6, 9..12],
        );
        assert_eq!(split.len(), 2);
        assert!(split[0].bottom() < split[1].origin.y);
    }

    #[test]
    fn popup_placement_never_overlaps_word_in_vertical_or_horizontal() {
        use super::place_lookup_popup;
        use gpui::{Bounds, point, px, size};

        let gap = 8.0;
        let margin = 12.0;
        let top_clear = 50.0;
        let vp = size(px(1200.0), px(800.0));

        // Vertical: word on left half -> opens to the right, clearing word_right + gap.
        let v_left = Bounds::new(point(px(260.0), px(120.0)), size(px(38.0), px(64.0)));
        let p = place_lookup_popup(
            v_left,
            v_left.origin,
            true,
            vp,
            400.0,
            340.0,
            top_clear,
            margin,
            gap,
        );
        assert!(p.left >= f32::from(v_left.right()) + gap - 0.01);
        assert!(p.left + p.width <= f32::from(vp.width) - margin + 0.01);

        // Vertical: word near right edge (start of vertical-rl page) -> opens to the left,
        // clearing word_left - gap.
        let v_right = Bounds::new(point(px(1080.0), px(120.0)), size(px(38.0), px(64.0)));
        let p = place_lookup_popup(
            v_right,
            v_right.origin,
            true,
            vp,
            400.0,
            340.0,
            top_clear,
            margin,
            gap,
        );
        assert!(p.left + p.width <= f32::from(v_right.origin.x) - gap + 0.01);
        assert!(p.left >= margin - 0.01);

        // Vertical: narrow window where neither side fits 400px -> shrinks width, still zero overlap.
        let narrow_vp = size(px(620.0), px(700.0));
        let v_mid = Bounds::new(point(px(290.0), px(120.0)), size(px(38.0), px(64.0)));
        let p = place_lookup_popup(
            v_mid,
            v_mid.origin,
            true,
            narrow_vp,
            400.0,
            340.0,
            top_clear,
            margin,
            gap,
        );
        if p.left < f32::from(v_mid.origin.x) {
            assert!(p.left + p.width <= f32::from(v_mid.origin.x) - gap + 0.01);
        } else {
            assert!(p.left >= f32::from(v_mid.right()) + gap - 0.01);
        }

        // Horizontal: word near top -> opens below, clearing word_bottom + gap.
        let h_top = Bounds::new(point(px(300.0), px(140.0)), size(px(72.0), px(28.0)));
        let p = place_lookup_popup(
            h_top,
            h_top.origin,
            false,
            vp,
            400.0,
            340.0,
            top_clear,
            margin,
            gap,
        );
        assert!(!p.placed_above);
        assert!(p.top >= f32::from(h_top.bottom()) + gap - 0.01);
        assert!(p.top + p.max_height <= f32::from(vp.height) - margin + 0.01);

        // Horizontal: word near bottom -> opens above, clearing word_top - gap.
        let h_bot = Bounds::new(point(px(300.0), px(680.0)), size(px(72.0), px(28.0)));
        let p = place_lookup_popup(
            h_bot,
            h_bot.origin,
            false,
            vp,
            400.0,
            340.0,
            top_clear,
            margin,
            gap,
        );
        assert!(p.placed_above);
        assert!(p.top + p.max_height <= f32::from(h_bot.origin.y) - gap + 0.01);
        assert!(p.top >= top_clear - 0.01);

        // Horizontal: short window, word in middle -> shrinks height, never covers word.
        let short_vp = size(px(900.0), px(420.0));
        let h_mid = Bounds::new(point(px(200.0), px(220.0)), size(px(72.0), px(28.0)));
        let p = place_lookup_popup(
            h_mid,
            h_mid.origin,
            false,
            short_vp,
            400.0,
            340.0,
            top_clear,
            margin,
            gap,
        );
        if p.placed_above {
            assert!(p.top + p.max_height <= f32::from(h_mid.origin.y) - gap + 0.01);
        } else {
            assert!(p.top >= f32::from(h_mid.bottom()) + gap - 0.01);
        }
    }

    #[test]
    fn a_popup_edge_follows_the_pointer_and_the_others_stay() {
        use super::{PopupPlacement, drag_popup};
        use crate::app::{PopupEdges, PopupResizeDrag};
        use gpui::{Bounds, point, px, size};

        let viewport = size(px(1200.0), px(800.0));
        // A short entry above its word: 150 of the 340 it may have.
        let start = PopupPlacement {
            left: 300.0,
            top: 200.0,
            width: 400.0,
            max_height: 340.0,
            placed_above: true,
        };
        let shown = Bounds::new(point(px(300.0), px(390.0)), size(px(400.0), px(150.0)));
        let drag = |edges, x, y| {
            let drag = PopupResizeDrag {
                start_mouse: point(px(0.0), px(0.0)),
                edges,
                start_size: [400.0, 340.0],
                start,
                shown,
            };
            drag_popup(&drag, point(px(x), px(y)), viewport, 50.0)
        };
        let none = PopupEdges::default();

        let right = PopupEdges {
            right: true,
            ..none
        };
        let (p, kept) = drag(right, -60.0, 30.0);
        assert_eq!((p.left, p.width, kept), (300.0, 340.0, [340.0, 340.0]));
        assert_eq!((p.top, p.max_height), (start.top, start.max_height));
        // Not out of the window.
        assert_eq!(drag(right, 900.0, 0.0).0.width, 888.0);

        let left = PopupEdges { left: true, ..none };
        let (p, _) = drag(left, -50.0, 0.0);
        assert_eq!((p.left, p.width), (250.0, 450.0));

        // The top goes up from the height entries may have, the bottom stays.
        let top = PopupEdges { top: true, ..none };
        let (p, kept) = drag(top, 0.0, -40.0);
        assert_eq!((p.top + p.max_height, p.max_height), (540.0, 380.0));
        assert!(p.placed_above && kept == [400.0, 380.0]);

        // The bottom is dragged from where it is seen, and the top stays.
        let bottom = PopupEdges {
            bottom: true,
            ..none
        };
        let (p, kept) = drag(bottom, 0.0, 60.0);
        assert_eq!((p.top, p.max_height, p.placed_above), (390.0, 398.0, false));
        assert_eq!(kept, [400.0, 398.0]);
    }

    #[test]
    fn vertical_tts_sentence_and_para_rects_merge_contiguous_cells() {
        use super::{VCellBase, VerticalPageElement};
        // Synthetic vertical column: 2-em indent (byte_off: None), then two sentences in para 0.
        let text = "第一句。第二句。";
        let mut col: Vec<VCellBase> = vec![
            VCellBase::new(0, None, '\u{3000}', None),
            VCellBase::new(0, None, '\u{3000}', None),
        ];
        for (boff, ch) in text.char_indices() {
            col.push(VCellBase::new(0, Some(boff), ch, None));
        }
        for (i, c) in col.iter_mut().enumerate() {
            c.pos = i as f32;
        }
        let (cell_w, cell_h, row_step, _) = VerticalPageElement::cell_metrics(20.0, 1.8);
        let second_start = "第一句。".len();
        let second_end = text.len();

        let mut sent_rects = Vec::new();
        VerticalPageElement::column_range_rects(
            &col,
            100.0,
            20.0,
            cell_w,
            cell_h,
            row_step,
            0,
            &(second_start..second_end),
            &mut sent_rects,
        );
        assert_eq!(sent_rects.len(), 1);
        // Starts at cell index 6 (2 indent + 4 chars of first sentence), spans 4 cells.
        assert!((f32::from(sent_rects[0].origin.y) - (20.0 + 6.0 * row_step)).abs() < 0.01);
        assert!(f32::from(sent_rects[0].size.height) > 3.0 * row_step);

        // Fallback whole-paragraph highlight skips the 2 synthetic indent cells and merges all 8 text cells.
        let mut para_rects = Vec::new();
        VerticalPageElement::column_para_rects(
            &col,
            100.0,
            20.0,
            cell_w,
            cell_h,
            row_step,
            0,
            &mut para_rects,
        );
        assert_eq!(para_rects.len(), 1);
        assert!((f32::from(para_rects[0].origin.y) - (20.0 + 2.0 * row_step)).abs() < 0.01);
        assert!(f32::from(para_rects[0].size.height) > 7.0 * row_step);
    }

    #[test]
    fn horizontal_spoiler_blobs_track_exact_word_bounds_and_ascenders() {
        use super::spoiler_horizontal_blobs;
        let line = "a play High";
        let fs = 16.0f32;
        let char_w = 8.0f32;
        let baseline = 40.0f32;
        let blobs = spoiler_horizontal_blobs(
            line,
            |idx| line[..idx].chars().count() as f32 * char_w,
            10.0,
            400.0,
            baseline,
            fs,
        );
        // Three short words ("a", "play", "High") -> three word-aligned blobs.
        assert_eq!(blobs.len(), 3);
        let pad_x = fs * 0.45;
        let pad_y = fs * 0.42;
        // "a" starts at x = 10.0 and ends at x = 18.0 (before pad_x).
        assert!((f32::from(blobs[0].rect.origin.x) - (10.0 - pad_x)).abs() < 0.01);
        assert!((f32::from(blobs[0].rect.right()) - (18.0 + pad_x)).abs() < 0.01);
        // "play" has both ascender ('l') and descender ('p','y'), so it is taller than "a".
        assert!(f32::from(blobs[1].rect.size.height) > f32::from(blobs[0].rect.size.height));
        // "High" starts at index 7 (x = 10 + 56 = 66) and ends at 11 (x = 10 + 88 = 98).
        assert!((f32::from(blobs[2].rect.origin.x) - (66.0 - pad_x)).abs() < 0.01);
        assert!((f32::from(blobs[2].rect.right()) - (98.0 + pad_x)).abs() < 0.01);
        // Top of "High" (tall) sits above top of "a" (x-height only).
        assert!(
            f32::from(blobs[2].rect.origin.y) < f32::from(blobs[0].rect.origin.y) - 0.1 * fs + 0.01
        );
        // Bottom of "a" (no descender) sits at baseline + 0.02*fs + pad_y.
        assert!((f32::from(blobs[0].rect.bottom()) - (baseline + 0.02 * fs + pad_y)).abs() < 0.01);
    }

    #[test]
    fn vertical_columns_mark_blur_and_hit_test_duchinese_spoilers() {
        use super::{
            VerticalPageElement, VerticalTypo, WordHighlightMode, cached_vertical_columns,
            spoiler_vertical_blobs,
        };
        use crate::store::{ChapterBlock, ChapterView};
        use std::collections::HashSet;

        let ch = ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: "Test".into(),
            page_header: None,
            paragraphs: vec![
                "几个孩子在树下玩儿。".into(),
                "Several children were playing under a tree.".into(),
            ],
            blocks: vec![
                ChapterBlock::Paragraph {
                    para_idx: 0,
                    uncounted: false,
                    spoiler: false,
                },
                ChapterBlock::Paragraph {
                    para_idx: 1,
                    uncounted: true,
                    spoiler: true,
                },
            ],
            page_breaks: Vec::new(),
            char_count: 10,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            layout: Vec::new(),
            has_indents: false,
            ..Default::default()
        };
        let cols = cached_vertical_columns(
            "test-vertical-spoiler",
            0,
            &ch,
            18,
            8,
            None,
            &HashSet::new(),
            WordHighlightMode::Off,
            hanstat_reading_core::lang::Lang::Zh,
            true,
            VerticalTypo::default(),
        );
        let chinese_cols: Vec<_> = cols
            .iter()
            .filter(|c| c.iter().any(|cell| cell.para_idx == 0))
            .collect();
        let spoiler_cols: Vec<_> = cols
            .iter()
            .filter(|c| c.iter().any(|cell| cell.para_idx == 1))
            .collect();
        assert!(!chinese_cols.is_empty());
        assert!(!spoiler_cols.is_empty());
        assert!(
            chinese_cols
                .iter()
                .all(|c| c.iter().all(|cell| !cell.spoiler))
        );
        assert!(
            spoiler_cols
                .iter()
                .all(|c| c.iter().all(|cell| cell.spoiler))
        );

        let fs = 20.0f32;
        let lh = 1.8f32;
        let (cell_w, cell_h, row_step, col_gap) = VerticalPageElement::cell_metrics(fs, lh);
        let hidden = HashSet::new();
        let chinese_blobs = spoiler_vertical_blobs(
            chinese_cols[0],
            200.0,
            20.0,
            cell_w,
            cell_h,
            row_step,
            fs,
            &hidden,
        );
        assert!(chinese_blobs.is_empty(), "Chinese text must not be blurred");

        let spoiler_blobs = spoiler_vertical_blobs(
            spoiler_cols[0],
            160.0,
            20.0,
            cell_w,
            cell_h,
            row_step,
            fs,
            &hidden,
        );
        assert!(
            !spoiler_blobs.is_empty(),
            "Unrevealed vertical spoiler must produce Gaussian blur blobs"
        );
        for b in &spoiler_blobs {
            assert!(f32::from(b.rect.size.width) > 0.0 && f32::from(b.rect.size.height) > 0.0);
        }

        let mut revealed = HashSet::new();
        revealed.insert(1usize);
        let after_reveal = spoiler_vertical_blobs(
            spoiler_cols[0],
            160.0,
            20.0,
            cell_w,
            cell_h,
            row_step,
            fs,
            &revealed,
        );
        assert!(
            after_reveal.is_empty(),
            "Revealed vertical spoiler must not produce blur blobs"
        );

        // Hit-testing clicks on the Chinese column returns None; clicking on the spoiler column returns Some(1).
        let bounds = gpui::Bounds::new(
            gpui::point(gpui::px(0.0), gpui::px(0.0)),
            gpui::size(gpui::px(600.0), gpui::px(600.0)),
        );
        let (pad_x, pad_y) = VerticalPageElement::pads(1.0);
        let right_edge = 600.0 - pad_x;
        let top_edge = pad_y;
        let first_spoiler_ci = cols
            .iter()
            .position(|c| c.iter().any(|cell| cell.spoiler))
            .unwrap();
        let zh_x = right_edge - cell_w * 0.5;
        assert_eq!(
            VerticalPageElement::hit_test_spoiler_para(
                &cols,
                &(0..cols.len()),
                bounds,
                gpui::point(gpui::px(zh_x), gpui::px(top_edge + 3.0 * row_step)),
                fs,
                lh,
                1.0,
            ),
            None
        );
        let sp_x = right_edge - (first_spoiler_ci as f32) * (cell_w + col_gap) - cell_w * 0.5;
        assert_eq!(
            VerticalPageElement::hit_test_spoiler_para(
                &cols,
                &(0..cols.len()),
                bounds,
                gpui::point(gpui::px(sp_x), gpui::px(top_edge + row_step)),
                fs,
                lh,
                1.0,
            ),
            Some(1)
        );
    }
}
