//! Universal popup dictionary hit-testing over any painted egui text.
//!
//! At the end of a frame, after all panels, tables, labels and windows have
//! painted their [`egui::Shape::Text`] galleys into [`egui::Context::graphics`],
//! [`ScreenLookup`] finds the character under the pointer on the topmost layer,
//! asks [`Popup`] to look it up, paints a highlight over the matched characters
//! on that layer, and supplies the screen anchor rect for the popup.

use super::popup::{self, LookupKey, Popup, ScreenSpot};
use eframe::egui::{self, LayerId, Pos2, Rect, Shape, epaint::TextShape, vec2};
use eframe::emath::TSTransform;
use std::hash::{Hash, Hasher};

/// A character hit inside a painted [`TextShape`].
#[derive(Clone)]
pub(super) struct ScreenHit {
    pub(super) spot: ScreenSpot,
    pub(super) layer_id: LayerId,
    pub(super) clip_rect: Rect,
    pub(super) to_global: TSTransform,
    pub(super) chars: Vec<char>,
    pub(super) local_rects: Vec<Rect>,
}

/// Active highlight for an open `Origin::Screen` lookup.
struct ActiveHighlight {
    spot: ScreenSpot,
    matched: usize,
    layer_id: LayerId,
    clip_rect: Rect,
    local_rects: Vec<Rect>,
    anchor_rect: Rect,
    /// Layer-local center of the first matched character, used to verify the
    /// underlying text is still at the same place on subsequent frames.
    probe_pos: Pos2,
    expected_char: char,
}

#[derive(Default)]
pub(super) struct ScreenLookup {
    pending: Option<ScreenHit>,
    active: Option<ActiveHighlight>,
}

impl ScreenLookup {
    pub(super) fn clear(&mut self) {
        self.pending = None;
        self.active = None;
    }

    /// Run hit-testing for new lookups (when `allow_new && key_held`), verify
    /// and paint the active screen highlight, and set `popup.anchor` when the
    /// root popup came from a screen lookup.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn update_and_paint(
        &mut self,
        ctx: &egui::Context,
        popup: &mut Popup,
        lookup_key: LookupKey,
        key_held: bool,
        now: f64,
        allow_new: bool,
        skip_layer: Option<LayerId>,
        in_reader: bool,
    ) {
        let pointer = ctx
            .pointer_hover_pos()
            .filter(|&p| allow_new && key_held && popup.has_terms() && !popup.contains(p));
        let hit = pointer.and_then(|p| find_hit(ctx, p, skip_layer));
        // Off any text with the key held: auto-hide's count, for a popup
        // opened from app text (the reader's pages count their own).
        if pointer.is_some() && hit.is_none() && popup.screen_origin().is_some() {
            popup.off_text(now, ctx);
        }
        if let Some(hit) = hit {
            let spot = hit.spot;
            if popup.point_screen(spot, &hit.chars, lookup_key, now, ctx) {
                self.pending = Some(hit);
            } else if self.pending.as_ref().is_none_or(|p| p.spot != spot)
                && self.active.as_ref().is_none_or(|a| a.spot != spot)
            {
                // Keep latest hit ready in case `rested` fires on a later frame.
                self.pending = Some(hit);
            }
        }

        let Some((spot, matched)) = popup.screen_origin() else {
            self.active = None;
            return;
        };

        let needs_build = self
            .active
            .as_ref()
            .is_none_or(|a| a.spot != spot || a.matched != matched);
        if needs_build {
            if let Some(hit) = self.pending.as_ref().filter(|h| h.spot == spot) {
                self.active = build_active(hit, matched);
            } else {
                self.active = None;
            }
        } else if let Some(active) = &self.active
            && !still_visible(ctx, active)
        {
            popup.close();
            self.active = None;
            return;
        }

        if let Some(active) = &self.active {
            let color = popup::default_theme(ctx, in_reader).highlight();
            let painter = ctx
                .layer_painter(active.layer_id)
                .with_clip_rect(active.clip_rect);
            for &r in &active.local_rects {
                painter.rect_filled(r, 3.0, color);
            }
            popup.anchor = Some(active.anchor_rect);
        }
    }
}

fn build_active(hit: &ScreenHit, matched: usize) -> Option<ActiveHighlight> {
    let start = hit.spot.char_index;
    let end = (start + matched).min(hit.local_rects.len());
    if start >= end {
        return None;
    }
    let slice: Vec<Rect> = hit.local_rects[start..end]
        .iter()
        .copied()
        .filter(|r| r.is_positive())
        .collect();
    if slice.is_empty() {
        return None;
    }
    let merged = merge_line_rects(&slice);
    let mut anchor: Option<Rect> = None;
    for &r in &merged {
        let clipped = r.intersect(hit.clip_rect);
        let global = hit.to_global * if clipped.is_positive() { clipped } else { r };
        anchor = Some(anchor.map_or(global, |a| a.union(global)));
    }
    let anchor_rect = anchor?;
    let first_rect = slice[0];
    let expected_char = *hit.chars.get(start)?;
    Some(ActiveHighlight {
        spot: hit.spot,
        matched,
        layer_id: hit.layer_id,
        clip_rect: hit.clip_rect,
        local_rects: merged,
        anchor_rect,
        probe_pos: first_rect.center(),
        expected_char,
    })
}

/// Group consecutive character rects on the same visual line into one rect per line.
pub(super) fn merge_line_rects(rects: &[Rect]) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::new();
    for &r in rects {
        if !r.is_positive() {
            continue;
        }
        if let Some(last) = out.last_mut()
            && (r.top() - last.top()).abs() < 2.0
            && (r.bottom() - last.bottom()).abs() < 2.0
        {
            *last = last.union(r);
        } else {
            out.push(r);
        }
    }
    out
}

/// Private Use Area glyphs (e.g. Phosphor icon font) are never dictionary words.
fn is_pua(c: char) -> bool {
    matches!(c, '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{FFFFD}' | '\u{100000}'..='\u{10FFFD}')
}

/// Find the painted text character directly under `pointer` on the topmost layer.
pub(super) fn find_hit(
    ctx: &egui::Context,
    pointer: Pos2,
    skip_layer: Option<LayerId>,
) -> Option<ScreenHit> {
    let layer_id = ctx.layer_id_at(pointer)?;
    if popup::is_popup_layer(layer_id) || Some(layer_id) == skip_layer {
        return None;
    }
    let from_global = ctx
        .layer_transform_from_global(layer_id)
        .unwrap_or_default();
    let to_global = ctx.layer_transform_to_global(layer_id).unwrap_or_default();
    let local_pos = from_global * pointer;

    ctx.graphics(|g| {
        let list = g.get(layer_id)?;
        let mut best = None;
        for (entry_idx, clipped) in list.all_entries().enumerate() {
            if !clipped.clip_rect.contains(local_pos) {
                continue;
            }
            let tf = clipped.transform_after_tessellation;
            let shape_pos = tf.inverse() * local_pos;
            if let Some(hit) = find_in_shape(
                &clipped.shape,
                shape_pos,
                clipped.clip_rect,
                tf,
                layer_id,
                entry_idx,
                0,
                to_global,
            ) {
                best = Some(hit);
            }
        }
        best
    })
}

#[allow(clippy::too_many_arguments)]
fn find_in_shape(
    shape: &Shape,
    shape_pos: Pos2,
    clip_rect: Rect,
    tf: TSTransform,
    layer_id: LayerId,
    entry_idx: usize,
    sub_idx: usize,
    to_global: TSTransform,
) -> Option<ScreenHit> {
    match shape {
        Shape::Text(ts) => hit_text_shape(
            ts, shape_pos, clip_rect, tf, layer_id, entry_idx, sub_idx, to_global,
        ),
        Shape::Vec(shapes) => {
            for (i, s) in shapes.iter().enumerate().rev() {
                if let Some(hit) = find_in_shape(
                    s,
                    shape_pos,
                    clip_rect,
                    tf,
                    layer_id,
                    entry_idx,
                    sub_idx.wrapping_mul(31).wrapping_add(i + 1),
                    to_global,
                ) {
                    return Some(hit);
                }
            }
            None
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn hit_text_shape(
    ts: &TextShape,
    shape_pos: Pos2,
    clip_rect: Rect,
    tf: TSTransform,
    layer_id: LayerId,
    entry_idx: usize,
    sub_idx: usize,
    to_global: TSTransform,
) -> Option<ScreenHit> {
    // Ignore rotated labels (e.g. chart axes).
    if ts.angle.abs() > 1e-4 {
        return None;
    }
    let galley_rect = ts.galley.rect.translate(ts.pos.to_vec2());
    if !galley_rect.expand(1.0).contains(shape_pos) {
        return None;
    }
    let rel = shape_pos - ts.pos;
    let mut hit_pos: Option<(usize, usize)> = None;
    'rows: for (ri, row) in ts.galley.rows.iter().enumerate() {
        if rel.y < row.min_y() || rel.y > row.max_y() {
            continue;
        }
        for (gi, g) in row.row.glyphs.iter().enumerate() {
            if g.advance_width <= 0.0 {
                continue;
            }
            let x0 = row.pos.x + g.pos.x;
            let x1 = x0 + g.advance_width;
            if rel.x >= x0 && rel.x <= x1 {
                if is_pua(g.chr) {
                    return None;
                }
                hit_pos = Some((ri, gi));
                break 'rows;
            }
        }
    }
    let (hit_ri, hit_gi) = hit_pos?;

    let mut chars = Vec::new();
    let mut local_rects = Vec::new();
    let mut char_index = 0;
    for (ri, row) in ts.galley.rows.iter().enumerate() {
        for (gi, g) in row.row.glyphs.iter().enumerate() {
            if ri == hit_ri && gi == hit_gi {
                char_index = chars.len();
            }
            chars.push(g.chr);
            let r = Rect::from_min_max(
                ts.pos + vec2(row.pos.x + g.pos.x, row.min_y()),
                ts.pos + vec2(row.pos.x + g.pos.x + g.advance_width, row.max_y()),
            );
            local_rects.push(tf * r);
        }
        if row.ends_with_newline {
            chars.push('\0');
            local_rects.push(Rect::NOTHING);
        }
    }

    let mut h = std::collections::hash_map::DefaultHasher::new();
    layer_id.hash(&mut h);
    entry_idx.hash(&mut h);
    sub_idx.hash(&mut h);
    ts.pos.x.to_bits().hash(&mut h);
    ts.pos.y.to_bits().hash(&mut h);
    ts.galley.text().hash(&mut h);
    let key = h.finish();

    Some(ScreenHit {
        spot: ScreenSpot { key, char_index },
        layer_id,
        clip_rect,
        to_global,
        chars,
        local_rects,
    })
}

/// Check that the text that opened `active` is still painted at the same place
/// on `active.layer_id` in the current frame.
fn still_visible(ctx: &egui::Context, active: &ActiveHighlight) -> bool {
    ctx.graphics(|g| {
        let Some(list) = g.get(active.layer_id) else {
            return false;
        };
        for clipped in list.all_entries() {
            if !clipped.clip_rect.contains(active.probe_pos) {
                continue;
            }
            let shape_pos = clipped.transform_after_tessellation.inverse() * active.probe_pos;
            if shape_has_char_at(&clipped.shape, shape_pos, active.expected_char) {
                return true;
            }
        }
        false
    })
}

fn shape_has_char_at(shape: &Shape, shape_pos: Pos2, expected: char) -> bool {
    match shape {
        Shape::Text(ts) => {
            if ts.angle.abs() > 1e-4 {
                return false;
            }
            let galley_rect = ts.galley.rect.translate(ts.pos.to_vec2());
            if !galley_rect.expand(1.0).contains(shape_pos) {
                return false;
            }
            let rel = shape_pos - ts.pos;
            for row in &ts.galley.rows {
                if rel.y < row.min_y() || rel.y > row.max_y() {
                    continue;
                }
                for g in &row.row.glyphs {
                    let x0 = row.pos.x + g.pos.x;
                    let x1 = x0 + g.advance_width;
                    if rel.x >= x0 && rel.x <= x1 {
                        return g.chr == expected;
                    }
                }
            }
            false
        }
        Shape::Vec(shapes) => shapes
            .iter()
            .rev()
            .any(|s| shape_has_char_at(s, shape_pos, expected)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn finds_chinese_word_in_painted_panel_and_ignores_clipped_or_occluded() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);

        let mut label_rect = Rect::NOTHING;
        let mut hit_result = None;
        for frame in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let resp = ui.label(egui::RichText::new("山川秀丽，日月同辉").size(20.0));
                    label_rect = resp.rect;
                });
                if frame == 2 {
                    // Point near the first character ('山').
                    let probe = pos2(label_rect.left() + 8.0, label_rect.center().y);
                    hit_result = find_hit(ui.ctx(), probe, None);
                }
            });
            out.textures_delta.clear();
        }
        let hit = hit_result.expect("should hit painted Chinese label");
        assert_eq!(hit.chars[hit.spot.char_index], '山');
        assert_eq!(
            popup::scan_text(&hit.chars, hit.spot.char_index, 16),
            "山川秀丽"
        );
    }

    #[test]
    fn skips_pua_icons_and_hits_following_chinese_text() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);

        let mut label_rect = Rect::NOTHING;
        let mut icon_hit = None;
        let mut word_hit = None;
        for frame in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let text = format!("{} 红楼梦", crate::icons::BOOKS);
                    let resp =
                        ui.label(crate::icons::rich(ui, egui::RichText::new(text).size(18.0)));
                    label_rect = resp.rect;
                });
                if frame == 2 {
                    let left = pos2(label_rect.left() + 4.0, label_rect.center().y);
                    let right = pos2(label_rect.right() - 10.0, label_rect.center().y);
                    icon_hit = find_hit(ui.ctx(), left, None);
                    word_hit = find_hit(ui.ctx(), right, None);
                }
            });
            out.textures_delta.clear();
        }
        assert!(icon_hit.is_none(), "PUA icon should not trigger lookup");
        let hit = word_hit.expect("text after icon should hit");
        assert_eq!(hit.chars[hit.spot.char_index], '梦');
    }

    #[test]
    fn merges_same_line_rects_and_keeps_wrapped_lines_separate() {
        let line1_a = Rect::from_min_max(pos2(10.0, 20.0), pos2(26.0, 40.0));
        let line1_b = Rect::from_min_max(pos2(26.0, 20.0), pos2(42.0, 40.0));
        let line2_a = Rect::from_min_max(pos2(10.0, 44.0), pos2(26.0, 64.0));
        let merged = merge_line_rects(&[line1_a, line1_b, line2_a]);
        assert_eq!(merged.len(), 2);
        assert_eq!(
            merged[0],
            Rect::from_min_max(pos2(10.0, 20.0), pos2(42.0, 40.0))
        );
        assert_eq!(merged[1], line2_a);
    }
}
