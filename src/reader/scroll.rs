//! Continuous vertical scroll reading mode for the desktop EPUB/TXT reader.
//!
//! Renders the open chapter's laid-out [`ChapterLayout`] flow continuously
//! (only drawing units overlapping the visible viewport in O(log N) time),
//! anchors reading position by character/source offset so resize/font/mode
//! changes never lose the sentence, prevents double-counting or scrollbar-jump
//! inflation in [`super::tracker::Tracker`], and persists progress and session
//! stats frequently for crash safety.

use super::layout::{ChapterLayout, Item, Params};
use super::theme::Theme;
use super::{
    AppDict, Geometry, Reader, Target, TextMenu, centered_note, draw_page, fonts, paint_item,
    paint_spoiler_blur, painter_free, popup, tree, tts,
};
use crate::icons;
use eframe::egui::{self, Pos2, Rect, pos2, vec2};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Vertical room reserved below the chapter flow for the chapter-end bar.
const FOOTER_H: f32 = 96.0;
/// Width of the scrollbar hit/track zone along the right edge of the paper sheet.
const SCROLLBAR_HIT_W: f32 = 16.0;
const SCROLLBAR_VISUAL_W: f32 = 5.0;
const SCROLLBAR_MIN_THUMB: f32 = 28.0;

#[derive(Default)]
pub(super) struct ScrollState {
    /// Current vertical scroll position in flow coordinates (`0.0..=max_y`).
    pub(super) y: f32,
    /// Maximum scroll position for the active chapter & viewport.
    pub(super) max_y: f32,
    /// Visible viewport height (points).
    pub(super) view_h: f32,
    /// Whether the scroll mode handled mouse wheel input this frame.
    pub(super) wheel_consumed: bool,
    /// User is currently dragging the vertical scrollbar thumb.
    pub(super) dragging_bar: bool,
    /// Pointer offset inside the scrollbar thumb when drag began.
    drag_grab_offset: f32,
}

/// Geometry for continuous scroll: a single full-height column centered on the desk.
pub(super) fn geometry_scroll(settings: &super::Settings, area: Rect) -> Geometry {
    let base = settings.size;
    let pad_x = (base * 2.2 * settings.margins).max(12.0);
    let pad_top = (base * 2.2 * settings.margins).max(24.0);
    let pad_bottom = (base * 2.2 * settings.margins).max(28.0);
    let desk = 12.0;
    let avail_w = (area.width() - 2.0 * desk).max(160.0);
    let avail_h = (area.height() - 2.0 * desk).max(200.0);
    let max_text = base * 34.0;
    let default_w = avail_w.min(max_text + 2.0 * pad_x).max(160.0);
    let min_w = (base * 4.0 + 2.0 * pad_x).max(160.0).min(avail_w);
    let page_w = settings
        .page_width
        .map_or(default_w, |w| w.clamp(min_w, avail_w.max(min_w)));
    let page_h = avail_h;
    let text_w = ((page_w - 2.0 * pad_x) / base).floor().max(4.0) * base;
    let inset_x = (page_w - text_w) / 2.0;
    let content = vec2(text_w, (page_h - pad_top - pad_bottom).max(base * 3.0));
    let x0 = area.center().x - page_w / 2.0;
    let y0 = area.top() + desk;
    let p0 = Rect::from_min_size(pos2(x0, y0), vec2(page_w, page_h));
    Geometry {
        pages: [p0, p0],
        spread: false,
        inset: vec2(inset_x, pad_top),
        content,
    }
}

impl Reader {
    /// Scroll by `delta_y` points in continuous scroll mode.
    /// When `as_reading` is true and the single-step distance is bounded,
    /// credits/debits characters through the reading tracker; large jumps
    /// (scrollbar scrubbing, Home/End) move the tracker base without counting.
    pub(super) fn scroll_by(&mut self, delta_y: f32, as_reading: bool) -> bool {
        let Some(l) = self.layouts.get(&self.spine).cloned() else {
            return false;
        };
        self.apply_scroll_delta(&l, delta_y, as_reading)
    }

    fn apply_scroll_delta(&mut self, l: &ChapterLayout, delta_y: f32, as_reading: bool) -> bool {
        let old_y = self.scroll_state.y;
        let new_y = (old_y + delta_y).clamp(0.0, self.scroll_state.max_y);
        if (new_y - old_y).abs() < 0.05 {
            return false;
        }
        self.scroll_state.y = new_y;
        self.turned_at = self.now;
        let max_reading_step = (self.scroll_state.view_h * 2.5).max(self.settings.size * 20.0);
        if as_reading && (new_y - old_y).abs() <= max_reading_step {
            self.tracker.turned();
        } else {
            self.tracker.jumped();
        }
        self.offset = l.flow_offset_at_y(new_y);
        self.sync_position(false);
        true
    }

    /// Scroll down by one viewport (with 2 lines of overlap), or advance chapter at bottom.
    pub(super) fn scroll_page_down(&mut self) {
        let step =
            (self.scroll_state.view_h - self.settings.size * 2.5).max(self.settings.size * 3.0);
        if self.scroll_state.y >= self.scroll_state.max_y - 1.0 {
            self.scroll_next_chapter();
        } else {
            self.scroll_by(step, true);
        }
    }

    /// Scroll up by one viewport (with 2 lines of overlap), or go to previous chapter at top.
    pub(super) fn scroll_page_up(&mut self) {
        let step =
            (self.scroll_state.view_h - self.settings.size * 2.5).max(self.settings.size * 3.0);
        if self.scroll_state.y <= 1.0 {
            self.scroll_prev_chapter();
        } else {
            self.scroll_by(-step, true);
        }
    }

    /// Scroll smoothly by `lines` body lines (negative = up, positive = down).
    pub(super) fn scroll_lines(&mut self, lines: f32) {
        let dy = lines * self.settings.size * self.settings.line_spacing;
        self.scroll_by(dy, true);
    }

    pub(super) fn scroll_home(&mut self) {
        self.turned_at = self.now;
        self.tracker.jumped();
        self.target = None;
        self.scroll_state.y = 0.0;
        self.offset = 0;
        self.sync_position(true);
    }

    pub(super) fn scroll_end(&mut self) {
        let Some(l) = self.layouts.get(&self.spine).cloned() else {
            return;
        };
        self.turned_at = self.now;
        self.tracker.jumped();
        self.target = None;
        self.scroll_state.y = self.scroll_state.max_y;
        self.offset = l.flow_offset_at_y(self.scroll_state.y);
        self.sync_position(true);
    }

    pub(super) fn scroll_next_chapter(&mut self) {
        self.forward = true;
        self.turned_at = self.now;
        self.tracker.turned();
        if self.spine + 1 < self.epub.spine.len() {
            self.go_chapter(self.spine + 1, Target::Offset(0));
            if self.peek.is_none() {
                self.sync_position(true);
            }
        } else if self.peek.is_none() {
            self.stats_finish();
        }
    }

    pub(super) fn scroll_prev_chapter(&mut self) {
        if self.spine == 0 {
            return;
        }
        self.forward = false;
        self.turned_at = self.now;
        self.tracker.turned();
        self.go_chapter(self.spine - 1, Target::Last);
        if self.peek.is_none() {
            self.position_needs_save = true;
        }
    }

    /// Follow read-aloud TTS in continuous scroll mode, scrolling gently to keep
    /// the spoken sentence visible.
    fn follow_reading_scroll(&mut self, l: &ChapterLayout, view_h: f32) -> Option<(usize, u32)> {
        let (spine, r) = self.tts.at()?;
        let target_y = (spine == self.spine)
            .then(|| l.flow_y_of_src(r.start))
            .flatten();
        let pad = (self.settings.size * 2.0).min(view_h * 0.25);
        let visible = target_y.is_some_and(|y| {
            y >= self.scroll_state.y && y <= self.scroll_state.y + (view_h - pad).max(1.0)
        });
        let key = (spine, r.start);
        if self.tts.last_at == Some(key) {
            self.tts.last_visible = visible;
            return None;
        }
        self.tts.last_at = Some(key);
        if !self.tts.last_visible || visible {
            self.tts.last_visible = visible;
            return None;
        }
        self.tts.last_visible = true;
        self.turned_at = self.now;
        if spine != self.spine {
            return Some((spine, r.start));
        }
        if let Some(y) = target_y {
            let desired = (y - view_h * 0.25).clamp(0.0, self.scroll_state.max_y);
            let delta = desired - self.scroll_state.y;
            self.forward = delta >= 0.0;
            self.apply_scroll_delta(l, delta, true);
        }
        None
    }

    /// Draw the continuous vertical scroll viewport inside the reader's `CentralPanel`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show_scroll(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        th: &Theme,
        area: Rect,
        now: f64,
        menus_open: bool,
        popup_was_open: bool,
        text_input_busy: bool,
        lookup_key: popup::LookupKey,
        key_held: bool,
        text_menu_id: egui::Id,
        text_menu_open: bool,
        play_page: bool,
        app_dict: &mut AppDict,
    ) {
        self.scroll_state.wheel_consumed = false;
        let g = geometry_scroll(&self.settings, area);
        if self.last_geom.is_some_and(|l| l.content != g.content) {
            self.resized_at = now;
        }
        self.last_geom = Some(g);
        let Some(fonts) = self.fonts_ready(ctx) else {
            centered_note(ui, area, "Loading fonts…");
            return;
        };
        let atlas_epoch = fonts::atlas_epoch(ctx);
        if self
            .font_atlas_epoch
            .is_some_and(|prev| prev != atlas_epoch)
        {
            self.invalidate_layouts();
        }
        self.font_atlas_epoch = Some(atlas_epoch);
        let params = Params {
            base: self.settings.size,
            content_w: g.content.x,
            page_h: g.content.y,
            line_spacing: self.settings.line_spacing,
            paragraph_spacing: self.settings.paragraph_spacing,
            squeeze_punct: self.settings.squeeze_punct,
            latin_gap: self.settings.latin_gap,
            fonts,
            serif_default: !self.settings.sans_default,
            text: th.ink,
            link: th.accent,
            rule: th.muted,
            page: th.page,
            dark: th.dark,
            vertical: false,
            popup: None,
            ko_breaks: self.settings.ko_breaks,
            ko_indent: self.settings.ko_indent,
        };
        let mode_flipped = self
            .params
            .as_ref()
            .is_some_and(|p| p.vertical != params.vertical);
        let settled = mode_flipped
            || (now - self.resized_at > 0.15
                && !text_input_busy
                && !self.scroll_state.dragging_bar
                && !ctx.input(|i| i.pointer.any_down()))
            || self.layouts.is_empty();
        if self.params.as_ref() != Some(&params) {
            if settled {
                self.params = Some(params);
                self.invalidate_layouts();
                self.drawn = Some(g);
            } else {
                ctx.request_repaint_after(Duration::from_millis(160));
            }
        } else {
            self.drawn = Some(g);
        }
        let g = self.drawn.unwrap_or(g);
        let Some(l) = self.layout(ctx, self.spine, Instant::now() + Duration::from_millis(4))
        else {
            centered_note(ui, area, "Opening…");
            return;
        };

        let page_rect = g.pages[0];
        let origin = page_rect.min + g.inset;
        let view_h = g.content.y;
        let flow_h = l.flow_height();
        let total_h = flow_h + FOOTER_H;
        let max_y = (total_h - view_h).max(0.0);
        self.scroll_state.view_h = view_h;
        self.scroll_state.max_y = max_y;

        if let Some(t) = self.target.take() {
            if l.pages.is_empty() {
                let n = self.epub.spine.len();
                if self.forward && self.spine + 1 < n {
                    self.go_chapter(self.spine + 1, Target::Offset(0));
                    if self.peek.is_none() {
                        self.position_needs_save = true;
                    }
                } else if !self.forward && self.spine > 0 {
                    self.go_chapter(self.spine - 1, Target::Last);
                    if self.peek.is_none() {
                        self.position_needs_save = true;
                    }
                }
                ctx.request_repaint();
                return;
            }
            let target_y = match &t {
                Target::Offset(o) => l.flow_y_of_offset(*o),
                Target::ReflowSrc { offset, src } => l
                    .flow_y_of_src(*src)
                    .unwrap_or_else(|| l.flow_y_of_offset(*offset)),
                Target::Src(s) => l
                    .flow_y_of_src(*s)
                    .map(|y| (y - view_h * 0.2).max(0.0))
                    .unwrap_or(max_y),
                Target::Anchor(a) => l.flow_y_of_anchor(a).unwrap_or(0.0),
                Target::Last => max_y,
            };
            self.scroll_state.y = target_y.clamp(0.0, max_y);
            self.offset = match t {
                Target::Offset(o) | Target::ReflowSrc { offset: o, .. } => o.min(l.text_total),
                Target::Src(_) | Target::Anchor(_) | Target::Last => {
                    l.flow_offset_at_y(self.scroll_state.y)
                }
            };
            if self.peek.is_none() {
                let flush = std::mem::take(&mut self.position_needs_save);
                self.sync_position(flush);
            }
        }
        self.scroll_state.y = self.scroll_state.y.clamp(0.0, max_y);
        // Keep `self.page` synced to the top visible page for TOC/helpers that inspect it.
        self.page = l
            .flow_visible_pages(self.scroll_state.y, self.scroll_state.y + 1.0)
            .start
            .min(l.pages.len().saturating_sub(1));

        // Handle smooth mouse wheel / trackpad scrolling before computing visible items.
        let over_dict = ctx
            .pointer_hover_pos()
            .is_some_and(|p| app_dict.contains(p) || self.translator.contains(p));
        let over_search = ctx
            .pointer_hover_pos()
            .is_some_and(|p| self.search.rect.is_some_and(|r| r.contains(p)));
        let can_wheel = !menus_open
            && !text_input_busy
            && self.selection_anchor.is_none()
            && !over_dict
            && !over_search;
        if can_wheel {
            let wheel_dy: f32 = ctx.input(|i| {
                i.raw
                    .events
                    .iter()
                    .map(|e| match e {
                        egui::Event::MouseWheel { unit, delta, .. } => match unit {
                            egui::MouseWheelUnit::Point => -delta.y,
                            egui::MouseWheelUnit::Line => -delta.y * self.settings.size * 2.6,
                            egui::MouseWheelUnit::Page => -delta.y * view_h * 0.85,
                        },
                        _ => 0.0,
                    })
                    .sum()
            });
            if wheel_dy.abs() > 0.01 {
                app_dict.close();
                self.translator.close();
                self.apply_scroll_delta(&l, wheel_dy, true);
            }
            self.scroll_state.wheel_consumed = true;
        }

        // Scrollbar interaction (on the right edge of the paper sheet).
        let bar_track = Rect::from_min_max(
            pos2(page_rect.right() - SCROLLBAR_HIT_W, origin.y),
            pos2(page_rect.right() - 2.0, origin.y + view_h),
        );
        let mut bar_jumped = false;
        if max_y > 0.5 && !menus_open && !text_input_busy {
            let thumb_h = ((view_h / total_h) * view_h).clamp(SCROLLBAR_MIN_THUMB, view_h * 0.9);
            let track_span = (view_h - thumb_h).max(1.0);
            let frac = (self.scroll_state.y / max_y).clamp(0.0, 1.0);
            let thumb_top = bar_track.top() + frac * track_span;
            let bar_resp = ui.interact(
                bar_track,
                egui::Id::unique("reader-scroll-bar"),
                egui::Sense::click_and_drag(),
            );
            if bar_resp.hovered() || self.scroll_state.dragging_bar {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if bar_resp.is_pointer_button_down_on()
                && ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary))
                && let Some(p) = ctx.input(|i| i.pointer.press_origin())
            {
                app_dict.close();
                self.translator.close();
                self.scroll_state.dragging_bar = true;
                if p.y >= thumb_top && p.y <= thumb_top + thumb_h {
                    self.scroll_state.drag_grab_offset = p.y - thumb_top;
                } else {
                    self.scroll_state.drag_grab_offset = thumb_h * 0.5;
                    let target_frac =
                        ((p.y - bar_track.top() - thumb_h * 0.5) / track_span).clamp(0.0, 1.0);
                    let delta = target_frac * max_y - self.scroll_state.y;
                    self.apply_scroll_delta(&l, delta, false);
                    bar_jumped = true;
                }
            }
            if self.scroll_state.dragging_bar {
                if ctx.input(|i| i.pointer.primary_down()) {
                    if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                        let target_frac =
                            ((p.y - bar_track.top() - self.scroll_state.drag_grab_offset)
                                / track_span)
                                .clamp(0.0, 1.0);
                        let delta = target_frac * max_y - self.scroll_state.y;
                        self.apply_scroll_delta(&l, delta, false);
                    }
                } else {
                    self.scroll_state.dragging_bar = false;
                    bar_jumped = true;
                }
            }
        } else {
            self.scroll_state.dragging_bar = false;
        }
        if bar_jumped && self.peek.is_none() {
            self.sync_position(true);
        }

        let scroll_y = self.scroll_state.y;
        let y1 = scroll_y + view_h;

        self.stats_place_scroll(&l, scroll_y, view_h);
        self.tts.page_src = l.flow_first_src_at_y(scroll_y).unwrap_or(0);
        self.tts.page_end = l.flow_first_src_at_y(y1).unwrap_or(u32::MAX);
        if play_page {
            self.peek_keep();
            let src = l.flow_first_src_at_y(scroll_y).unwrap_or(0);
            self.tts.play_from(self.spine, src, &self.tts_settings);
        }

        let resp = ui.interact(
            area,
            egui::Id::unique("reader-scroll-page"),
            egui::Sense::click_and_drag(),
        );
        let primary_click = resp.clicked_by(egui::PointerButton::Primary);
        let secondary_click = resp.clicked_by(egui::PointerButton::Secondary);
        let spoken_chapter = if self.peek.is_none()
            && !text_input_busy
            && !self.scroll_state.dragging_bar
            && !resp.is_pointer_button_down_on()
            && !primary_click
            && !secondary_click
        {
            self.follow_reading_scroll(&l, view_h)
        } else {
            None
        };

        let scroll_y = self.scroll_state.y;
        let y0 = scroll_y;
        let y1 = scroll_y + view_h;
        let off = vec2(origin.x, origin.y - scroll_y);
        let clip = Rect::from_min_size(origin, g.content);

        if self
            .selection
            .as_ref()
            .is_some_and(|range| !l.flow_shows_text(y0, y1, range))
        {
            self.selection = None;
        }

        let hit_text = |p: Pos2| clip.contains(p).then(|| l.flow_char_at(p - off)).flatten();
        let hit_link = |p: Pos2| {
            clip.contains(p).then(|| {
                l.flow_links(y0, y1)
                    .find(|link| link.rect.translate(off).contains(p))
                    .map(|link| link.target)
            })?
        };
        let hit_spoiler = |p: Pos2| {
            clip.contains(p).then(|| {
                l.flow_spoilers(y0, y1)
                    .find(|s| s.rect.translate(off).contains(p))
                    .map(|s| s.id)
            })?
        };

        let spine = self.spine;
        let primary = egui::PointerButton::Primary;
        if !popup_was_open
            && !self.scroll_state.dragging_bar
            && resp.is_pointer_button_down_on()
            && let Some(p) = ctx.input(|i| {
                i.pointer
                    .button_pressed(primary)
                    .then(|| i.pointer.press_origin())
                    .flatten()
            })
            && !bar_track.contains(p)
            && !hit_spoiler(p).is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id)))
            && hit_text(p).is_some()
        {
            self.selection_anchor = l.flow_caret_near(p - off, y0, y1);
            resp.request_focus();
        }
        let dragged = resp.dragged_by(primary);
        if let Some(anchor) = self.selection_anchor
            && (dragged || resp.drag_stopped_by(primary))
            && let Some(p) = resp.interact_pointer_pos()
            && let Some(end) = l.flow_caret_near(p - off, y0, y1)
        {
            self.selection = (anchor != end).then(|| anchor.min(end)..anchor.max(end));
        }
        if !ctx.input(|i| i.pointer.button_down(primary)) {
            self.selection_anchor = None;
        }
        let had_selection = self.selection.is_some();
        if primary_click && !popup_was_open {
            self.selection = None;
        }

        let menu_position = if secondary_click && !menus_open && !text_input_busy {
            ctx.input(|i| {
                i.events.iter().rev().find_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Secondary,
                        pressed: false,
                        ..
                    } => Some(*pos),
                    _ => None,
                })
            })
            .filter(|&p| {
                (hit_text(p).is_some()
                    && !hit_spoiler(p)
                        .is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id))))
                    || (self.selection.is_some() && page_rect.contains(p))
            })
        } else {
            None
        };
        if let Some(p) = menu_position {
            app_dict.close();
            let hit_sentence = hit_text(p).and_then(|src| {
                let ch = self.chapter(self.spine)?;
                let sentences = tts::sentences_of(&ch);
                let sentence = sentences.get(tts::sentence_at(&sentences, src))?;
                sentence.contains(&src).then_some(sentence.clone())
            });
            let target = hit_sentence.as_ref().map(|s| popup::Spot {
                spine: self.spine,
                src: s.start,
            });
            let sentence = hit_sentence.map(|s| (s.start, s.end));
            self.text_menu = Some(TextMenu {
                position: p,
                target,
                sentence,
            });
        }
        if menu_position.is_some() || text_menu_open {
            let change = if menu_position.is_some() {
                Some(egui::SetOpenCommand::Bool(true))
            } else if primary_click {
                Some(egui::SetOpenCommand::Bool(false))
            } else {
                None
            };
            self.show_text_menu(&resp, text_menu_id, change);
        } else if self.selection.is_some()
            && !ctx.text_edit_focused()
            && ctx.input(|i| i.events.contains(&egui::Event::Copy))
        {
            self.copy_selection(ctx);
        }
        if self.text_menu.is_some() && !egui::Popup::is_id_open(ctx, text_menu_id) {
            self.text_menu = None;
        }

        let mut hovered_blurred_spoiler: Option<u32> = None;
        if !popup_was_open && menu_position.is_none() && !self.scroll_state.dragging_bar {
            if dragged && self.selection_anchor.is_some() {
                ctx.set_cursor_icon(egui::CursorIcon::Text);
            } else if let Some(p) = resp.hover_pos() {
                if hit_link(p).is_some() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                } else if let Some(id) =
                    hit_spoiler(p).filter(|&id| !self.revealed_spoilers.contains(&(spine, id)))
                {
                    hovered_blurred_spoiler = Some(id);
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                } else if hit_text(p).is_some() {
                    ctx.set_cursor_icon(egui::CursorIcon::Text);
                }
            }
        }
        if key_held
            && !menus_open
            && menu_position.is_none()
            && self.selection_anchor.is_none()
            && !self.scroll_state.dragging_bar
            && let Some(h) = resp.hover_pos()
            && !hit_spoiler(h).is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id)))
            && let Some(src) = hit_text(h)
            && let Some(ch) = self.chapter(self.spine)
            && let Some(dict) = app_dict.popup_mut()
        {
            let spot = popup::Spot {
                spine: self.spine,
                src,
            };
            let word = self.popup_word_here(src);
            dict.point(spot, &ch, lookup_key, now, ctx, word);
        }
        if key_held
            && !menus_open
            && menu_position.is_none()
            && self.selection_anchor.is_none()
            && let Some(h) = resp.hover_pos()
            && hit_text(h).is_none()
            && let Some(dict) = app_dict.popup_mut()
            && !dict.contains(h)
        {
            dict.off_text(now, ctx);
        }
        if hovered_blurred_spoiler.is_some() {
            resp.clone()
                .on_hover_text_at_pointer("Click to reveal this spoiler");
        }

        let reading = self
            .tts
            .at()
            .filter(|(sp, _)| *sp == self.spine)
            .map(|(_, r)| r);
        let highlight = app_dict
            .popup_mut()
            .map(|d| d.highlight_spans(self.spine))
            .unwrap_or_default();
        let translated = self.translator.highlight(self.spine);
        let stats_line = self.stats_line(crate::reading_stats::now());
        let marked = self
            .words
            .frame(&self.settings.words)
            .then(|| self.chapter(self.spine))
            .flatten();
        let shown_src = l.flow_src_in_y(y0, y1);
        if !shown_src.is_empty() {
            if marked.is_some() {
                self.words.want(self.spine, shown_src.clone());
            }
            self.want_popup_words(app_dict, shown_src);
        }

        // Draw paper sheet and clipped continuous chapter flow.
        draw_page(ui, th, page_rect, 0, false);
        let clip_pad = vec2(g.inset.x * 0.5, 4.0);
        let painter = ui.painter_at(clip.expand2(clip_pad));
        let ppp = ctx.pixels_per_point();
        let hl_pad = vec2(1.0, 0.0);

        let visible_pages = l.flow_visible_pages(y0, y1);
        let mut mark_meshes: Vec<Arc<egui::epaint::Mesh>> = Vec::new();
        if let Some(ch) = marked.as_ref() {
            for p_idx in visible_pages {
                if let Some(mesh) = self.words.page(th, &l, ch, spine, p_idx, off, ppp) {
                    mark_meshes.push(mesh);
                }
            }
        }

        if let Some(r) = &reading {
            for r in l.flow_char_rects(y0, y1, r.clone()) {
                painter.rect_filled(r.translate(off).expand2(hl_pad), 3.0, th.reading());
            }
        }
        for span in &highlight {
            for r in l.flow_char_rects(y0, y1, span.clone()) {
                let r = r.translate(off);
                painter.rect_filled(r.expand2(hl_pad), 3.0, th.highlight());
                if let Some(dict) = app_dict.popup_mut() {
                    dict.anchor = Some(dict.anchor.map_or(r, |a| a.union(r)));
                }
            }
        }
        if let Some(range) = &translated {
            for r in l.flow_char_rects(y0, y1, range.clone()) {
                let r = r.translate(off);
                painter.rect_filled(r.expand2(hl_pad), 3.0, th.highlight());
                self.translator.anchor = Some(self.translator.anchor.map_or(r, |a| a.union(r)));
            }
        }

        let mut marks_painted = false;
        l.for_each_flow_render_item(y0, y1, |i, spoiler| {
            if spoiler.is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id))) {
                return;
            }
            if !marks_painted
                && !mark_meshes.is_empty()
                && !matches!(l.items[i], Item::Fill { .. } | Item::Frame { .. })
            {
                marks_painted = true;
                for m in mark_meshes.drain(..) {
                    painter.add(egui::Shape::Mesh(m));
                }
            }
            paint_item(&mut self.images, th, &painter, &l.items[i], off, ppp);
        });
        if !marks_painted {
            for m in mark_meshes {
                painter.add(egui::Shape::Mesh(m));
            }
        }
        for s in l.flow_spoilers(y0, y1) {
            if !self.revealed_spoilers.contains(&(spine, s.id)) {
                paint_spoiler_blur(
                    &painter,
                    th,
                    s,
                    off,
                    false,
                    hovered_blurred_spoiler == Some(s.id),
                );
            }
        }
        if let Some((sp, range)) = &self.search_hit
            && *sp == self.spine
        {
            for r in l.flow_char_rects(y0, y1, range.clone()) {
                painter.rect_filled(r.translate(off).expand2(hl_pad), 3.0, th.search_hit());
            }
        }
        if let Some(range) = &self.selection {
            for r in l.flow_char_rects(y0, y1, range.clone()) {
                painter.rect_filled(r.translate(off), 2.0, ui.visuals().selection.bg_fill);
            }
        }

        // Inline chapter-end navigation bar at the bottom of the chapter flow.
        let mut go_prev_ch = false;
        let mut go_next_ch = false;
        let footer_top = origin.y + flow_h - scroll_y + 20.0;
        let footer_rect = Rect::from_min_size(
            pos2(origin.x, footer_top),
            vec2(g.content.x, FOOTER_H - 28.0),
        );
        if footer_rect.intersects(clip) {
            let line_y = footer_rect.top();
            painter.line_segment(
                [
                    pos2(footer_rect.left(), line_y),
                    pos2(footer_rect.right(), line_y),
                ],
                egui::Stroke::new(1.0, th.muted.gamma_multiply(0.35)),
            );
            let btn_rect = Rect::from_min_max(
                pos2(footer_rect.left(), (line_y + 12.0).max(clip.top())),
                pos2(footer_rect.right(), footer_rect.bottom().min(clip.bottom())),
            );
            if btn_rect.height() >= 24.0 {
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(btn_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                child.set_clip_rect(clip);
                if self.spine > 0
                    && child
                        .button(icons::text(
                            ctx,
                            icons::CARET_LEFT,
                            "Previous chapter",
                            14.0,
                        ))
                        .clicked()
                {
                    go_prev_ch = true;
                }
                child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let has_next = self.spine + 1 < self.epub.spine.len();
                    let label = if has_next {
                        "Next chapter"
                    } else {
                        "Finish book"
                    };
                    let icon = if has_next {
                        icons::CARET_RIGHT
                    } else {
                        icons::CHECK
                    };
                    if ui.button(icons::text(ctx, icon, label, 14.0)).clicked() {
                        go_next_ch = true;
                    }
                });
            }
        }

        // Draw subtle scrollbar thumb along the right edge of the paper sheet.
        if max_y > 0.5 {
            let thumb_h = ((view_h / total_h) * view_h).clamp(SCROLLBAR_MIN_THUMB, view_h * 0.9);
            let track_span = (view_h - thumb_h).max(1.0);
            let frac = (scroll_y / max_y).clamp(0.0, 1.0);
            let thumb_top = bar_track.top() + frac * track_span;
            let bar_x = page_rect.right() - SCROLLBAR_VISUAL_W - 4.0;
            let thumb_rect =
                Rect::from_min_size(pos2(bar_x, thumb_top), vec2(SCROLLBAR_VISUAL_W, thumb_h));
            let alpha = if self.scroll_state.dragging_bar {
                0.65
            } else {
                0.28
            };
            painter_free(ui).rect_filled(
                thumb_rect,
                SCROLLBAR_VISUAL_W * 0.5,
                th.muted.gamma_multiply(alpha),
            );
        }

        // Running head and chapter progress indicator in the top/bottom margins.
        let small = egui::FontId::new((self.settings.size * 0.62).max(11.0), fonts::fixed(ctx));
        if let Some(t) = self.toc_label().map(str::to_owned) {
            let mut job = egui::text::LayoutJob::simple_singleline(t, small.clone(), th.muted);
            job.wrap.max_width = (page_rect.width() - 2.0 * g.inset.x).max(1.0);
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let at = pos2(page_rect.center().x, page_rect.top() + g.inset.y * 0.45);
            let rect = egui::Align2::CENTER_CENTER.anchor_size(at, galley.size());
            painter_free(ui).galley(rect.min, galley, th.muted);
        }
        if self.settings.bottom_bar.page_number {
            let pct = if max_y <= 0.5 {
                100
            } else {
                ((scroll_y / max_y).clamp(0.0, 1.0) * 100.0).round() as u32
            };
            let folio = painter_free(ui).text(
                pos2(page_rect.center().x, page_rect.bottom() - g.inset.y * 0.5),
                egui::Align2::CENTER_CENTER,
                format!("{pct}%"),
                small.clone(),
                th.muted,
            );
            ui.interact(
                folio.expand(3.0),
                egui::Id::unique("reader-scroll-folio"),
                egui::Sense::hover(),
            )
            .on_hover_text(format!("Continuous scroll · {pct}% through this chapter"));
        }
        if let Some(line) = &stats_line {
            let parts = Self::draw_stats_line(
                ui,
                th,
                &g,
                1,
                line,
                &small,
                self.settings.bottom_bar.page_number,
            );
            for (i, (r, hover, click)) in parts.into_iter().enumerate() {
                let sense = if click {
                    egui::Sense::click()
                } else {
                    egui::Sense::hover()
                };
                let id = egui::Id::unique(("reader-scroll-stats-line", i));
                let r = ui
                    .interact(r.expand(3.0), id, sense)
                    .on_hover_text(self.stats_hint(ctx, hover, click));
                if click && !popup_was_open {
                    if r.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if r.clicked() {
                        if self.tracker.listening() {
                            self.stats_open = true;
                        } else {
                            self.stats_toggle();
                        }
                    }
                }
            }
        }

        if go_prev_ch {
            self.scroll_prev_chapter();
        } else if go_next_ch {
            self.scroll_next_chapter();
        } else if primary_click
            && !self.scroll_state.dragging_bar
            && let Some(p) = resp.interact_pointer_pos()
            && !bar_track.contains(p)
        {
            if popup_was_open {
                self.settings_open = false;
                self.stats_open = false;
                self.tts.panel_open = false;
                app_dict.close();
                self.translator.close();
            } else if let Some(t) = hit_link(p) {
                if let Some(ch) = self.chapter(self.spine)
                    && let Some(tree::LinkTarget::Chapter { path, fragment }) =
                        ch.links.get(t as usize).cloned()
                {
                    self.follow(&path, fragment);
                }
            } else if let Some(id) = hit_spoiler(p) {
                let key = (self.spine, id);
                if !self.revealed_spoilers.contains(&key) {
                    self.revealed_spoilers.insert(key);
                } else if !had_selection {
                    self.revealed_spoilers.remove(&key);
                }
            } else if let Some(src) = hit_text(p)
                && self.tts.active()
            {
                self.peek_keep();
                self.tts.play_from(self.spine, src, &self.tts_settings);
            }
        }
        if let Some((spine, src)) = spoken_chapter {
            self.forward = spine > self.spine;
            self.tracker.turned();
            self.go_chapter(spine, Target::Src(src));
            if self.peek.is_none() {
                self.position_needs_save = true;
            }
            ctx.request_repaint();
        }
    }
}
