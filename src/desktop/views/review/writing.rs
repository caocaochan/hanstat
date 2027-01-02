//! Writing pad on a Review card (`docs/review-mockups/writing.png`) and
//! standalone Writing cards (`Own::Write`, `docs/review-plan.md` §9).
//!
//! - On a standalone Writing card (`Own::Write`), renders the full card front:
//!   clozed sentence with per-character slots that fill in live as each
//!   character is completed (Japanese kanji+kana words leave okurigana inline),
//!   tone-coloured reading + optional audio replay, masked meaning, and the
//!   one-character-at-a-time writing pad.
//! - On any other card, opens on demand via the brush button in the study bar,
//!   study menu, or Leech sheet.

use crate::app::YeduApp;
use crate::components::{ButtonVariant, button, card, icon_button, pill_badge, tip};
use crate::icons::{Icon, icon};
use crate::theme::{YeduTheme, with_alpha};
use crate::views::reader::popup_row::resolve_tone_color;
use gpui::{
    Bounds, Context, CursorStyle, Div, FontWeight, LineCap, LineJoin, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PathBuilder, PathStyle, Pixels, Point, StrokeOptions, canvas,
    div, fill, point, prelude::*, px, rems, size,
};
use hanstat_review::card::{PromptPiece, WritingPrompt};
use hanstat_review::strokes::{GRID, Stroke, StrokeLibrary, StrokeOutcome, WritingPad};
use hanstat_review::typography::CardPart;
use std::cell::Cell;
use std::rc::Rc;

/// Interactive state for the writing pad inside `Studying`.
pub struct WritingState {
    pub pad: WritingPad,
    pub active_stroke: Stroke,
    pub drawing: bool,
    pub prefer_ja: bool,
    pub prompt: String,
    pub reading: String,
    /// Present when rendering a standalone Writing card (`Own::Write`) front.
    pub card_prompt: Option<WritingPrompt>,
    pub bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl WritingState {
    /// On-demand practice pad opened on any card.
    pub fn new(
        word: &str,
        prompt: String,
        reading: String,
        prefer_ja: bool,
        lib: &StrokeLibrary,
    ) -> Self {
        Self {
            pad: WritingPad::new(word, lib, prefer_ja),
            active_stroke: Vec::new(),
            drawing: false,
            prefer_ja,
            prompt,
            reading,
            card_prompt: None,
            bounds: Rc::new(Cell::new(None)),
        }
    }

    /// Standalone Writing card (`Own::Write`) front state.
    pub fn from_prompt(prompt: WritingPrompt, lib: &StrokeLibrary) -> Self {
        let targets: Vec<char> = prompt
            .targets
            .iter()
            .filter_map(|s| s.chars().next())
            .collect();
        let prefer_ja = prompt.prefer_ja;
        let reading = prompt
            .reading
            .iter()
            .map(|t| t.text.as_str())
            .collect::<String>();
        let meaning = prompt.meaning.clone();
        Self {
            pad: WritingPad::new_targets(targets, lib, prefer_ja),
            active_stroke: Vec::new(),
            drawing: false,
            prefer_ja,
            prompt: meaning,
            reading,
            card_prompt: Some(prompt),
            bounds: Rc::new(Cell::new(None)),
        }
    }

    pub fn is_standalone(&self) -> bool {
        self.card_prompt.is_some()
    }

    fn to_grid(&self, pos: Point<Pixels>) -> Option<[f32; 2]> {
        let b = self.bounds.get()?;
        let w = f32::from(b.size.width).max(1.0);
        let h = f32::from(b.size.height).max(1.0);
        let x = ((f32::from(pos.x) - f32::from(b.origin.x)) / w * GRID).clamp(0.0, GRID);
        let y = ((f32::from(pos.y) - f32::from(b.origin.y)) / h * GRID).clamp(0.0, GRID);
        Some([x, y])
    }

    pub fn begin_stroke(&mut self, pos: Point<Pixels>) {
        if let Some(pt) = self.to_grid(pos) {
            self.active_stroke.clear();
            self.active_stroke.push(pt);
            self.drawing = true;
        }
    }

    pub fn extend_stroke(&mut self, pos: Point<Pixels>) {
        if !self.drawing {
            return;
        }
        if let Some(pt) = self.to_grid(pos) {
            let keep = self.active_stroke.last().is_none_or(|last| {
                let dx = pt[0] - last[0];
                let dy = pt[1] - last[1];
                dx * dx + dy * dy >= 36.0
            });
            if keep {
                self.active_stroke.push(pt);
            }
        }
    }

    pub fn finish_stroke(&mut self, snap: bool) -> Option<StrokeOutcome> {
        if !self.drawing {
            return None;
        }
        self.drawing = false;
        let stroke = std::mem::take(&mut self.active_stroke);
        if stroke.len() >= 2 {
            Some(self.pad.submit(stroke, snap))
        } else {
            None
        }
    }
}

/// Renders either the standalone Writing Card front (`Own::Write`) or the
/// on-demand practice writing pad (`docs/review-mockups/writing.png`).
pub fn render(app: &YeduApp, width: f32, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let Some(w) = app.review.study.as_ref().and_then(|s| s.writing.as_ref()) else {
        return div();
    };
    let standalone = w.is_standalone();
    let narrow = width < 580.0 * th.ui_scale;
    let pad_side = if narrow {
        (width - 64.0).clamp(220.0, 320.0)
    } else {
        (300.0 * th.ui_scale).min(width * 0.48)
    };

    let drawn_strokes = w.pad.drawn.clone();
    let active_stroke = w.active_stroke.clone();
    let hint_stroke = w.pad.hint_stroke().cloned();
    let remaining_guides: Vec<Stroke> = if w.pad.show_hint {
        w.pad
            .expected
            .as_ref()
            .map(|e| e.iter().skip(w.pad.done_strokes + 1).cloned().collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let next_num = w.pad.done_strokes + 1;
    let bounds_cell = w.bounds.clone();

    let ink = th.text;
    let accent = th.mauve;
    let ghost = with_alpha(th.mauve, if th.dark { 0.22 } else { 0.16 });
    let grid_line = with_alpha(th.card_border, if th.dark { 0.55 } else { 0.7 });
    let badge_bg = th.base;
    let stroke_w = px((pad_side * 0.034).clamp(7.0, 13.0));
    let hint_w = px((pad_side * 0.036).clamp(7.5, 13.5));

    let pad_canvas = canvas(
        move |bounds, _, _| {
            bounds_cell.set(Some(bounds));
        },
        move |b, (), window, _| {
            let map_pt = |p: [f32; 2]| {
                point(
                    b.left() + b.size.width * (p[0] / GRID),
                    b.top() + b.size.height * (p[1] / GRID),
                )
            };

            // Dashed cross-hair center guides (`writing.png`).
            let mid_x = b.left() + b.size.width * 0.5;
            let mid_y = b.top() + b.size.height * 0.5;
            let mut dash_h = PathBuilder::stroke(px(1.0)).dash_array(&[px(5.0), px(5.0)]);
            dash_h.move_to(point(b.left() + px(8.0), mid_y));
            dash_h.line_to(point(b.right() - px(8.0), mid_y));
            if let Ok(path) = dash_h.build() {
                window.paint_path(path, grid_line);
            }
            let mut dash_v = PathBuilder::stroke(px(1.0)).dash_array(&[px(5.0), px(5.0)]);
            dash_v.move_to(point(mid_x, b.top() + px(8.0)));
            dash_v.line_to(point(mid_x, b.bottom() - px(8.0)));
            if let Ok(path) = dash_v.build() {
                window.paint_path(path, grid_line);
            }

            // Faint remaining strokes when hint is visible.
            for s in &remaining_guides {
                paint_polyline(s, &map_pt, stroke_w, ghost, window);
            }

            // Completed strokes.
            for s in &drawn_strokes {
                paint_polyline(s, &map_pt, stroke_w, ink, window);
            }

            // Highlighted hint stroke + starting dot.
            if let Some(hint) = &hint_stroke {
                paint_polyline(hint, &map_pt, hint_w, accent, window);
                if let Some(&start) = hint.first() {
                    let c = map_pt(start);
                    let r = px(11.0);
                    let badge_bounds = Bounds::new(point(c.x - r, c.y - r), size(r * 2.0, r * 2.0));
                    window.paint_quad(fill(badge_bounds, badge_bg).corner_radii(r));
                    let inner_r = px(7.5);
                    let inner_bounds = Bounds::new(
                        point(c.x - inner_r, c.y - inner_r),
                        size(inner_r * 2.0, inner_r * 2.0),
                    );
                    window.paint_quad(
                        fill(inner_bounds, with_alpha(accent, 0.22)).corner_radii(inner_r),
                    );
                }
            }

            // In-progress live stroke.
            if active_stroke.len() >= 2 {
                paint_polyline(&active_stroke, &map_pt, stroke_w, accent, window);
            }
        },
    );

    let hint_num_overlay = w.pad.hint_stroke().and_then(|s| s.first()).map(|&start| {
        let left_px = (start[0] / GRID) * pad_side - 11.0;
        let top_px = (start[1] / GRID) * pad_side - 11.0;
        div()
            .absolute()
            .left(px(left_px))
            .top(px(top_px))
            .size(px(22.0))
            .rounded_full()
            .bg(th.base)
            .border_1()
            .border_color(th.mauve)
            .flex()
            .items_center()
            .justify_center()
            .text_size(rems(11.0 / 16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.mauve_ink)
            .child(next_num.to_string())
    });

    let pad_box = div()
        .id("writing-pad-canvas")
        .relative()
        .flex_none()
        .size(px(pad_side))
        .rounded(px(16.0))
        .bg(th.base)
        .border_1()
        .border_color(th.card_border)
        .cursor(CursorStyle::Crosshair)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|app, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if let Some(w) = app.review.study.as_mut().and_then(|s| s.writing.as_mut()) {
                    w.begin_stroke(ev.position);
                    cx.notify();
                }
            }),
        )
        .on_mouse_move(cx.listener(|app, ev: &MouseMoveEvent, _, cx| {
            if let Some(w) = app.review.study.as_mut().and_then(|s| s.writing.as_mut())
                && w.drawing
            {
                w.extend_stroke(ev.position);
                cx.notify();
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|app, _: &MouseUpEvent, _, cx| {
                app.finish_writing_stroke(cx);
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|app, _: &MouseUpEvent, _, cx| {
                app.finish_writing_stroke(cx);
            }),
        )
        .child(pad_canvas.size_full())
        .children(hint_num_overlay);

    // Multi-character selector row for words with >1 character.
    let char_chips = (w.pad.chars.len() > 1).then(|| {
        let mut row = div().flex().flex_wrap().justify_center().gap(px(6.0));
        for (i, ch) in w.pad.chars.iter().enumerate() {
            let active = i == w.pad.index;
            let done = w.pad.is_slot_complete(i);
            let answered = app.review.study.as_ref().is_some_and(|s| s.answered);
            let fg = if active {
                th.mauve_ink
            } else if done {
                th.green_ink
            } else {
                th.subtext1
            };
            let label = if done || answered {
                ch.to_string()
            } else {
                format!("{}", i + 1)
            };
            row = row.child(
                div()
                    .id(("writing-char", i))
                    .min_w(th.sz(34.0))
                    .h(th.sz(30.0))
                    .px(px(10.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(if active {
                        th.mauve
                    } else if done {
                        with_alpha(th.green, 0.55)
                    } else {
                        th.card_border
                    })
                    .bg(if active {
                        with_alpha(th.mauve, if th.dark { 0.2 } else { 0.14 })
                    } else if done {
                        with_alpha(th.green, if th.dark { 0.14 } else { 0.1 })
                    } else {
                        th.card_bg
                    })
                    .cursor(CursorStyle::PointingHand)
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(4.0))
                    .text_size(rems(13.0 / 16.0))
                    .font_weight(if active || done {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(fg)
                    .when(done, |d| d.child(icon(Icon::Confirm, 12.0, false, fg)))
                    .child(label)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.select_writing_char(i, cx);
                    })),
            );
        }
        row
    });

    let can_hint = w.pad.is_guided() && !w.pad.is_complete();
    let can_undo = !w.pad.drawn.is_empty();
    let next_freehand = (!w.pad.is_guided())
        .then(|| w.pad.next_incomplete())
        .flatten();
    let all_done = w.pad.all_complete();

    let controls = div()
        .flex_1()
        .min_w(th.sz(200.0))
        .flex()
        .flex_col()
        .justify_center()
        .gap(th.sz(10.0))
        .child(
            div()
                .text_size(rems(15.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if all_done { th.green_ink } else { th.text })
                .child(if all_done && standalone {
                    "Ready — press Show answer".to_owned()
                } else {
                    w.pad.status_line()
                }),
        )
        .child(
            div()
                .text_size(rems(13.0 / 16.0))
                .text_color(w.pad.feedback.map_or(th.muted, |_| th.mauve_ink))
                .child(w.pad.feedback.unwrap_or(if w.pad.chars.len() > 1 {
                    "Write one character at a time."
                } else {
                    "Draw with the mouse, a pen or a tablet."
                })),
        )
        .when(w.pad.is_guided(), |d| {
            d.child(
                button(
                    "writing-hint",
                    "Show next stroke",
                    Some(Icon::Hint),
                    ButtonVariant::Secondary,
                    !can_hint,
                    th,
                )
                .w_full()
                .when(can_hint, |b| {
                    b.on_click(cx.listener(|app, _, _, cx| {
                        if let Some(w) = app.review.study.as_mut().and_then(|s| s.writing.as_mut())
                        {
                            w.pad.show_next_stroke();
                            cx.notify();
                        }
                    }))
                }),
            )
        })
        .children(next_freehand.map(|next_idx| {
            button(
                "writing-next-char",
                format!("Next character ({}/{})", next_idx + 1, w.pad.chars.len()),
                Some(Icon::Next),
                ButtonVariant::Secondary,
                false,
                th,
            )
            .w_full()
            .on_click(cx.listener(move |app, _, _, cx| {
                app.select_writing_char(next_idx, cx);
            }))
        }))
        .child(
            button(
                "writing-undo",
                "Undo stroke",
                Some(Icon::Undo),
                ButtonVariant::Secondary,
                !can_undo,
                th,
            )
            .w_full()
            .when(can_undo, |b| {
                b.on_click(cx.listener(|app, _, _, cx| {
                    if let Some(w) = app.review.study.as_mut().and_then(|s| s.writing.as_mut()) {
                        w.pad.undo_stroke();
                        cx.notify();
                    }
                }))
            }),
        )
        .child(
            button(
                "writing-clear",
                "Clear",
                Some(Icon::Eraser),
                ButtonVariant::Secondary,
                !can_undo,
                th,
            )
            .w_full()
            .when(can_undo, |b| {
                b.on_click(cx.listener(|app, _, _, cx| {
                    if let Some(w) = app.review.study.as_mut().and_then(|s| s.writing.as_mut()) {
                        w.pad.clear();
                        cx.notify();
                    }
                }))
            }),
        );

    let top_block: Div = if let Some(prompt) = &w.card_prompt {
        render_standalone_prompt(app, w, prompt, th, cx)
    } else {
        div()
            .w_full()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .when(!w.prompt.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(rems(1.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .truncate()
                                .child(w.prompt.clone()),
                        )
                    })
                    .when(!w.reading.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(rems(14.0 / 16.0))
                                .text_color(th.mauve_ink)
                                .child(w.reading.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(pill_badge("Write it", th.mauve, th.mauve_ink, th.dark))
                    .child(
                        icon_button("writing-close", Icon::Close, false, None, th)
                            .tooltip(tip("Close writing pad", th.dark))
                            .on_click(cx.listener(|app, _, _, cx| app.toggle_writing_pad(cx))),
                    ),
            )
    };

    card(th)
        .w(px(width.min(680.0 * th.ui_scale)))
        .max_w_full()
        .p(th.sz(24.0))
        .rounded(px(18.0))
        .flex()
        .flex_col()
        .gap(th.sz(16.0))
        .child(top_block)
        .children(char_chips)
        .child(
            div()
                .w_full()
                .flex()
                .when(narrow, Div::flex_col)
                .items_center()
                .gap(th.sz(24.0))
                .child(pad_box)
                .child(controls),
        )
}

/// Renders the Writing Card front header: `"Write it"` pill, clozed sentence
/// with live-filling per-character slots, tone-coloured reading + audio button,
/// and masked meaning.
fn render_standalone_prompt(
    app: &YeduApp,
    w: &WritingState,
    prompt: &WritingPrompt,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let shown = app.review.study.as_ref().and_then(|s| s.shown());
    let look = shown
        .map(|s| {
            app.card_look_for(
                s.drawn.lang,
                s.drawn.traditional,
                Some(s.card.deck),
                None,
                false,
            )
        })
        .unwrap_or_else(|| app.card_look(None, false));
    let sent_p = look.typo.part(CardPart::Sentence);
    let read_p = look.typo.part(CardPart::Reading);
    let mean_p = look.typo.part(CardPart::Meaning);
    let sc = look.typo.scale * th.ui_scale;
    let sent_fs = (sent_p.size * 1.1 * sc).clamp(14.0, 56.0);
    let read_fs = (read_p.size * sc).clamp(12.0, 48.0);
    let mean_fs = (mean_p.size * 0.85 * sc).clamp(12.0, 42.0);

    let slot_pill = |idx: usize, ch: &str, th: &YeduTheme, cx: &mut Context<YeduApp>| {
        let active = idx == w.pad.index;
        let done = w.pad.is_slot_complete(idx);
        let text = if done {
            ch.to_owned()
        } else {
            "＿".to_owned()
        };
        div()
            .id(("writing-sent-slot", idx))
            .flex()
            .items_center()
            .justify_center()
            .min_w(th.sz(30.0))
            .px(px(6.0))
            .py(px(1.0))
            .mx(px(2.0))
            .rounded(px(7.0))
            .border_1()
            .border_color(if active {
                th.mauve
            } else if done {
                with_alpha(th.green, 0.55)
            } else {
                th.card_border
            })
            .bg(if active {
                with_alpha(th.mauve, if th.dark { 0.22 } else { 0.14 })
            } else if done {
                with_alpha(th.green, if th.dark { 0.15 } else { 0.10 })
            } else {
                th.mantle
            })
            .cursor(CursorStyle::PointingHand)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if active {
                th.mauve_ink
            } else if done {
                th.green_ink
            } else {
                th.muted
            })
            .child(text)
            .on_click(cx.listener(move |app, _, _, cx| {
                app.select_writing_char(idx, cx);
            }))
    };

    // Clozed sentence (or standalone blank slots when the card has no sentence).
    let mut sentence_row = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .font_family(sent_p.font.clone())
        .font_weight(sent_p.weight)
        .text_size(px(sent_fs))
        .line_height(px((sent_fs * 1.55).round()))
        .text_color(th.text);

    if !prompt.sentence.is_empty() {
        for piece in &prompt.sentence {
            match piece {
                PromptPiece::Text { text } => {
                    sentence_row = sentence_row.child(div().max_w_full().child(text.clone()));
                }
                PromptPiece::Slot { index, ch } => {
                    sentence_row = sentence_row.child(slot_pill(*index, ch, th, cx));
                }
            }
        }
    } else {
        for (idx, ch) in prompt.targets.iter().enumerate() {
            sentence_row = sentence_row.child(slot_pill(idx, ch, th, cx));
        }
    }

    // Tone-coloured reading + optional word audio button.
    let cfg = &app.dict_engine.config;
    let has_reading_or_sound = !prompt.reading.is_empty() || !prompt.sounds.is_empty();
    let reading_row = has_reading_or_sound.then(|| {
        let mut r = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(8.0));
        if !prompt.reading.is_empty() {
            let mut syls = div()
                .flex()
                .flex_wrap()
                .justify_center()
                .font_family(read_p.font.clone())
                .font_weight(read_p.weight)
                .text_size(px(read_fs));
            for t in &prompt.reading {
                let color = if t.tone > 0 && cfg.tone_colors {
                    resolve_tone_color(t.tone, cfg, th)
                } else {
                    th.mauve_ink
                };
                syls = syls.child(div().text_color(color).child(t.text.clone()));
            }
            r = r.child(syls);
        }
        if let Some(&sound_idx) = prompt.sounds.first() {
            r = r.child(
                div()
                    .id("writing-play-sound")
                    .size(th.sz(28.0))
                    .rounded(px(8.0))
                    .bg(th.surface0)
                    .hover(|s| s.bg(th.surface1))
                    .cursor(CursorStyle::PointingHand)
                    .flex()
                    .items_center()
                    .justify_center()
                    .tooltip(tip("Play pronunciation", th.dark))
                    .child(icon(Icon::Sound, 15.0, false, th.mauve_ink))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.play_writing_sound(sound_idx, cx);
                    })),
            );
        }
        r
    });

    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(th.sz(10.0))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .child(pill_badge("Write it", th.mauve, th.mauve_ink, th.dark))
                .when(w.pad.chars.len() > 1, |d| {
                    d.child(
                        div()
                            .text_size(rems(12.5 / 16.0))
                            .text_color(th.muted)
                            .child(format!(
                                "Character {} of {}",
                                w.pad.index + 1,
                                w.pad.chars.len()
                            )),
                    )
                }),
        )
        .child(sentence_row)
        .children(reading_row)
        .when(!prompt.meaning.is_empty(), |d| {
            d.child(
                div()
                    .max_w(th.sz(560.0))
                    .text_center()
                    .font_family(mean_p.font.clone())
                    .font_weight(mean_p.weight)
                    .text_size(px(mean_fs))
                    .text_color(th.subtext1)
                    .child(prompt.meaning.clone()),
            )
        })
}

fn paint_polyline(
    pts: &[[f32; 2]],
    map_pt: &impl Fn([f32; 2]) -> Point<Pixels>,
    width: Pixels,
    color: gpui::Hsla,
    window: &mut gpui::Window,
) {
    if pts.len() < 2 {
        return;
    }
    let screen: Vec<Point<Pixels>> = pts.iter().map(|&p| map_pt(p)).collect();
    let mut clean: Vec<Point<Pixels>> = Vec::with_capacity(screen.len());
    for p in screen {
        if clean.last().is_none_or(|prev| {
            let dx = f32::from(p.x - prev.x);
            let dy = f32::from(p.y - prev.y);
            dx * dx + dy * dy >= 1.5
        }) {
            clean.push(p);
        }
    }
    if clean.len() < 2 {
        return;
    }

    let opts = StrokeOptions::default()
        .with_line_width(f32::from(width))
        .with_line_cap(LineCap::Round)
        .with_line_join(LineJoin::Round)
        .with_tolerance(0.05);
    let mut pb = PathBuilder::default().with_style(PathStyle::Stroke(opts));
    pb.move_to(clean[0]);
    if clean.len() == 2 {
        pb.line_to(clean[1]);
    } else {
        // Corner-preserving quadratic Bézier smoothing: smooth curves along
        // gentle bends, crisp rounded corners at intentional hooks/turns (>70°).
        let mid = |a: Point<Pixels>, b: Point<Pixels>| point((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        for i in 1..clean.len() - 1 {
            let prev = clean[i - 1];
            let curr = clean[i];
            let next = clean[i + 1];
            let ux = f32::from(curr.x - prev.x);
            let uy = f32::from(curr.y - prev.y);
            let vx = f32::from(next.x - curr.x);
            let vy = f32::from(next.y - curr.y);
            let ulen = (ux * ux + uy * uy).sqrt().max(1e-4);
            let vlen = (vx * vx + vy * vy).sqrt().max(1e-4);
            let cos_turn = (ux * vx + uy * vy) / (ulen * vlen);
            if cos_turn < 0.30 {
                // Sharp intentional corner (e.g. top-right turn or hook): keep vertex.
                pb.line_to(curr);
            } else {
                let to = if i == clean.len() - 2 {
                    next
                } else {
                    mid(curr, next)
                };
                pb.curve_to(to, curr);
            }
        }
        let last = clean[clean.len() - 1];
        pb.line_to(last);
    }
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}
