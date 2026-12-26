//! Selecting and copying text in the lookup popup.
//!
//! The rows of a popup are a virtual list, so a selection is kept as places in the rows, not as
//! painted elements. Its text comes from building the selected rows once more.

use crate::app::YeduApp;
use crate::dict_popup::LookupModifier;
use crate::views::reader::{ReaderModifierLookupTargets, popup_text_between};
use gpui::{Context, MouseButton, MouseMoveEvent, Pixels, Point, SharedString};
use std::ops::Range;
use std::time::Duration;

/// A place in a popup: the row, the text in it, and the byte in that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct PopupTextPos {
    pub row: usize,
    pub part: usize,
    pub byte: usize,
}

/// One text of a popup row.
#[derive(Clone, Debug)]
pub struct PopupPiece {
    pub row: usize,
    pub part: usize,
    /// What stands between it and the text before it in a copy.
    pub before: &'static str,
    /// Leading bytes that are never copied (a fold's arrow).
    pub skip: usize,
    pub text: SharedString,
}

/// A text under the pointer.
pub struct PopupTextHit {
    pub row: usize,
    pub part: usize,
    pub text: SharedString,
    /// The character under the pointer, and the gap between characters nearest to it.
    pub at: usize,
    pub caret: usize,
    /// A click on the text does something, so it takes no double click.
    pub action: bool,
    /// First and last part of the text it is a piece of, when that is shown in several.
    pub joined: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Char,
    Word,
    Text,
}

#[derive(Clone, Copy, Debug)]
struct Selection {
    level: usize,
    /// Lookup and layout revision: the rows are others after a change.
    revs: (u64, u64),
    unit: Unit,
    /// What the press selected; a drag adds to it.
    origin: (PopupTextPos, PopupTextPos),
    range: (PopupTextPos, PopupTextPos),
}

#[derive(Default)]
pub struct PopupSelect {
    selection: Option<Selection>,
    /// The pointer, while the button is down.
    dragging: Option<Point<Pixels>>,
    drag_seq: u64,
    /// Popup level and place of the last press on its text.
    press: Option<(usize, Point<Pixels>)>,
    /// The Copy menu: popup level and place.
    pub menu: Option<(usize, Point<Pixels>)>,
}

/// The selected text of `pieces`.
pub fn copied_text(mut pieces: Vec<PopupPiece>, start: PopupTextPos, end: PopupTextPos) -> String {
    pieces.sort_by_key(|p| (p.row, p.part));
    let mut out = String::new();
    for p in &pieces {
        let Some(range) = selected_bytes(p.row, p.part, p.text.len(), start, end) else {
            continue;
        };
        let Some(text) = p.text.get(range.start.max(p.skip)..range.end) else {
            continue;
        };
        // Thin spaces only pad the pills.
        let text = text.replace('\u{2009}', "");
        if text.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str(p.before);
        }
        out.push_str(&text);
    }
    out.trim().to_owned()
}

/// The selected bytes of one text.
pub fn selected_bytes(
    row: usize,
    part: usize,
    len: usize,
    start: PopupTextPos,
    end: PopupTextPos,
) -> Option<Range<usize>> {
    let here = (row, part);
    if here < (start.row, start.part) || here > (end.row, end.part) {
        return None;
    }
    let from = if here == (start.row, start.part) {
        start.byte.min(len)
    } else {
        0
    };
    let to = if here == (end.row, end.part) {
        end.byte.min(len)
    } else {
        len
    };
    (from < to).then_some(from..to)
}

/// The run of characters around `at` that a double click selects.
fn word_range(text: &str, at: usize) -> Range<usize> {
    let class = |c: char| {
        if hanstat::chars::is_han(c) || hanstat_reading_core::chars::is_kana(c) {
            2
        } else {
            // Combining marks and apostrophes belong to their word.
            u8::from(c.is_alphanumeric() || matches!(c, '\'' | '’' | '\u{300}'..='\u{36f}'))
        }
    };
    let Some(c) = text.get(at..).and_then(|t| t.chars().next()) else {
        return text.len()..text.len();
    };
    let kind = class(c);
    if kind == 0 {
        return at..at + c.len_utf8();
    }
    let start = text[..at]
        .char_indices()
        .rev()
        .take_while(|&(_, c)| class(c) == kind)
        .last()
        .map_or(at, |(i, _)| i);
    let end = text[at..]
        .char_indices()
        .find(|&(_, c)| class(c) != kind)
        .map_or(text.len(), |(i, _)| at + i);
    start..end
}

fn unit_at(hit: &PopupTextHit, unit: Unit) -> (PopupTextPos, PopupTextPos) {
    let cjk = |c: char| hanstat::chars::is_han(c) || hanstat_reading_core::chars::is_kana(c);
    if let Some((first, last)) = hit.joined
        && (unit == Unit::Text || (unit == Unit::Word && hit.text.chars().any(cjk)))
    {
        let at = |part, byte| PopupTextPos {
            row: hit.row,
            part,
            byte,
        };
        return (at(first, 0), at(last, usize::MAX));
    }
    let bytes = match unit {
        Unit::Char => hit.caret..hit.caret,
        Unit::Word => word_range(&hit.text, hit.at),
        Unit::Text => 0..hit.text.len(),
    };
    let at = |byte| PopupTextPos {
        row: hit.row,
        part: hit.part,
        byte,
    };
    (at(bytes.start), at(bytes.end))
}

impl YeduApp {
    fn popup_revs(&self, level: usize) -> (u64, u64) {
        (self.popup_lookup_rev[level], self.popup_layout_rev[level])
    }

    /// Start and end of the text selected in popup `level`.
    pub fn popup_selected(&self, level: usize) -> Option<(PopupTextPos, PopupTextPos)> {
        let s = self.popup_select.selection.as_ref()?;
        (s.level == level
            && self.active_lookup.is_some()
            && level <= self.popup_children.len()
            && s.revs == self.popup_revs(level)
            && s.range.0 < s.range.1)
            .then_some(s.range)
    }

    pub fn popup_has_selection(&self) -> bool {
        self.popup_select
            .selection
            .is_some_and(|s| self.popup_selected(s.level).is_some())
    }

    /// Text is selected or being selected: the popup stays.
    pub fn popup_select_busy(&self) -> bool {
        // The question where cards go belongs to the popup, too.
        self.popup_select.dragging.is_some()
            || self.popup_has_selection()
            || self.review.ask.is_some()
    }

    /// Whether moving the pointer must not look words up now. With a held key other than Ctrl
    /// it may, as that is no key of copying.
    pub fn popup_lookup_off(&self) -> bool {
        self.popup_select.dragging.is_some()
            || self.review.ask.is_some()
            || self.popup_has_selection()
                && matches!(
                    self.dict_engine.modifier,
                    LookupModifier::None | LookupModifier::Ctrl
                )
    }

    /// Clears the selection and its menu. `false` when there was neither.
    pub fn clear_popup_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let had = self.popup_select.menu.take().is_some() | self.popup_has_selection();
        self.popup_select.selection = None;
        self.popup_select.dragging = None;
        if had {
            self.notify_dict_popup(cx);
        }
        had
    }

    /// Where the button went down on the text of popup `level`.
    pub fn popup_pressed(&self, level: usize) -> Option<Point<Pixels>> {
        self.popup_select
            .press
            .filter(|p| p.0 == level)
            .map(|p| p.1)
    }

    /// The button went down in popup `level`.
    pub fn press_popup_text(
        &mut self,
        level: usize,
        pos: Point<Pixels>,
        clicks: usize,
        targets: &ReaderModifierLookupTargets,
        cx: &mut Context<Self>,
    ) {
        self.clear_popup_selection(cx);
        self.popup_select.press = Some((level, pos));
        let Some(hit) = targets.popup_text_at(level, pos, true) else {
            return;
        };
        if self.reader_selection.take().is_some() {
            cx.notify();
        }
        let unit = match clicks {
            2 if !hit.action => Unit::Word,
            3.. if !hit.action => Unit::Text,
            _ => Unit::Char,
        };
        let origin = unit_at(&hit, unit);
        self.popup_select.selection = Some(Selection {
            level,
            revs: self.popup_revs(level),
            unit,
            origin,
            range: origin,
        });
        self.popup_select.dragging = Some(pos);
        self.popup_select.drag_seq += 1;
        let seq = self.popup_select.drag_seq;
        self.notify_dict_popup(cx);
        // Scrolls while the pointer is held past an edge.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let on = this.update(cx, |app, cx| app.scroll_popup_selection(seq, cx));
                if !on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn scroll_popup_selection(&mut self, seq: u64, cx: &mut Context<Self>) -> bool {
        let (Some(pos), Some(sel)) = (self.popup_select.dragging, self.popup_select.selection)
        else {
            return false;
        };
        if self.popup_select.drag_seq != seq {
            return false;
        }
        let scrolled = self
            .dict_popup_view
            .update(cx, |view, cx| view.scroll_towards(sel.level, pos.y, cx));
        if scrolled {
            self.extend_popup_selection(pos, cx);
        }
        true
    }

    fn extend_popup_selection(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(mut sel) = self.popup_select.selection else {
            return;
        };
        let mut inside = pos;
        if let Some(body) = self.dict_popup_view.read(cx).body_bounds(sel.level) {
            inside.y = pos.y.clamp(body.top(), body.bottom().max(body.top()));
        }
        let Some(hit) = self
            .reader_hover_targets
            .popup_text_at(sel.level, inside, false)
        else {
            return;
        };
        let head = unit_at(&hit, sel.unit);
        let range = (sel.origin.0.min(head.0), sel.origin.1.max(head.1));
        if range != sel.range {
            sel.range = range;
            self.popup_select.selection = Some(sel);
            self.notify_dict_popup(cx);
        }
    }

    /// Follows the pointer with the selection. `false` when none is being made.
    pub fn drag_popup_selection(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        if self.popup_select.dragging.is_none() {
            return false;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            self.end_popup_selection();
            return false;
        }
        self.popup_select.dragging = Some(ev.position);
        self.extend_popup_selection(ev.position, cx);
        true
    }

    pub fn end_popup_selection(&mut self) {
        self.popup_select.dragging = None;
        if !self.popup_has_selection() {
            self.popup_select.selection = None;
        }
    }

    /// Selects all text of the popup that was clicked last. `false` when none was.
    pub fn select_all_popup_text(&mut self, level: Option<usize>, cx: &mut Context<Self>) -> bool {
        let Some(level) = level.or(self.popup_select.press.map(|p| p.0)) else {
            return false;
        };
        if self.active_lookup.is_none() || level > self.popup_children.len() {
            return false;
        }
        let all = (
            PopupTextPos::default(),
            PopupTextPos {
                row: usize::MAX,
                part: usize::MAX,
                byte: usize::MAX,
            },
        );
        self.popup_select.menu = None;
        self.popup_select.selection = Some(Selection {
            level,
            revs: self.popup_revs(level),
            unit: Unit::Char,
            origin: all,
            range: all,
        });
        self.notify_dict_popup(cx);
        true
    }

    /// Copies the selected text. `false` when none is selected.
    pub fn copy_popup_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(level) = self.popup_select.selection.map(|s| s.level) else {
            return false;
        };
        let Some((start, end)) = self.popup_selected(level) else {
            return false;
        };
        self.popup_select.menu = None;
        let text = popup_text_between(self, &cx.entity(), level, start, end);
        if !text.is_empty() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            self.push_toast("Copied selection to clipboard", cx);
        }
        self.notify_dict_popup(cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(row: usize, part: usize, before: &'static str, skip: usize, text: &str) -> PopupPiece {
        PopupPiece {
            row,
            part,
            before,
            skip,
            text: text.to_owned().into(),
        }
    }

    fn at(row: usize, part: usize, byte: usize) -> PopupTextPos {
        PopupTextPos { row, part, byte }
    }

    #[test]
    fn a_selection_copies_as_it_is_shown() {
        let pieces = vec![
            // Built before the word, but shown after it.
            piece(0, 20, " ", 0, "shuō huà"),
            piece(0, 10, "\n", 0, "说话"),
            piece(1, 0, "\n", 0, "CC-CEDICT"),
            piece(2, 0, "\n", 0, "1."),
            piece(2, 1, " ", 0, "\u{2009}verb\u{2009} to speak"),
            piece(3, 1, "\n", "▸ ".len(), "▸ Examples"),
        ];
        let all = copied_text(pieces.clone(), at(0, 0, 0), at(usize::MAX, 0, 0));
        assert_eq!(all, "说话 shuō huà\nCC-CEDICT\n1. verb to speak\nExamples");
        // From inside one text to inside another.
        let some = copied_text(pieces.clone(), at(0, 10, 3), at(1, 0, 2));
        assert_eq!(some, "话 shuō huà\nCC");
        // Only the arrow: nothing to copy.
        assert_eq!(copied_text(pieces, at(3, 1, 0), at(3, 1, 4)), "");
    }

    #[test]
    fn a_word_in_several_texts_is_selected_whole() {
        // Kana with its pitch: every mora is a text.
        let hit = PopupTextHit {
            row: 0,
            part: 101,
            text: "な".into(),
            at: 0,
            caret: 0,
            action: false,
            joined: Some((100, 101)),
        };
        let pieces = || {
            vec![
                piece(0, 1000, "\n", 0, "仮名"),
                piece(0, 100, "\n", 0, "か"),
                piece(0, 101, "", 0, "な"),
                piece(0, 500, " ", 0, "[0]"),
            ]
        };
        let (start, end) = unit_at(&hit, Unit::Word);
        assert_eq!(copied_text(pieces(), start, end), "かな");
        let all = copied_text(pieces(), at(0, 0, 0), at(usize::MAX, 0, 0));
        assert_eq!(all, "かな [0]\n仮名");
    }

    #[test]
    fn a_double_click_selects_one_word() {
        let text = "to speak, 说话 (shuō)";
        let word = |at: &str| &text[word_range(text, text.find(at).unwrap())];
        assert_eq!(word("eak"), "speak");
        assert_eq!(word("话"), "说话");
        assert_eq!(word("uō"), "shuō");
        assert_eq!(word(","), ",");
        assert_eq!(word_range(text, text.len()), text.len()..text.len());
    }
}
