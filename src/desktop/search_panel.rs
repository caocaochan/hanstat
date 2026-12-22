//! Where the reader's search panel sits, so that it never hides the match it
//! just jumped to.

use crate::app::{ReaderLayoutMode, YeduApp};
use gpui::{App, Bounds, Context, Entity, Pixels, Window, px};
use std::cell::RefCell;
use std::rc::Rc;

/// The current match as the page painted it: each piece of it with the area
/// it was clipped to.
pub type MatchRects = Rc<RefCell<Vec<(Bounds<Pixels>, Bounds<Pixels>)>>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchPanel {
    #[default]
    Right,
    Left,
    /// One line without the results, at the top or the bottom of the page.
    BarTop,
    BarBottom,
}

impl SearchPanel {
    pub fn is_bar(self) -> bool {
        matches!(self, Self::BarTop | Self::BarBottom)
    }

    /// Where the panel goes so that `word` stays in view: it moves only if it
    /// has to, to the other side first, and to a bar if the word is under both.
    /// `drawer`: the width of the panel at a side.
    pub fn clear_of(self, word: &[Bounds<Pixels>], page: Bounds<Pixels>, drawer: Pixels) -> Self {
        let gap = px(12.0);
        let bar = page.size.height / 3.0;
        let hides = |panel: Self| {
            word.iter().any(|w| match panel {
                Self::Right => w.right() > page.right() - drawer - gap,
                Self::Left => w.left() < page.left() + drawer + gap,
                Self::BarTop => w.top() < page.top() + bar,
                Self::BarBottom => w.bottom() > page.bottom() - bar,
            })
        };
        let sides: &[Self] = if self.is_bar() {
            &[]
        } else {
            &[Self::Right, Self::Left]
        };
        std::iter::once(self)
            .chain(sides.iter().copied())
            .chain([Self::BarTop, Self::BarBottom])
            .find(|&p| !hides(p))
            .unwrap_or(Self::BarBottom)
    }
}

/// What a placement was made for; it is made again when any of it changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    jump: u64,
    page: Bounds<Pixels>,
    drawer: Pixels,
    layout: ReaderLayoutMode,
}

/// After the page is painted: move the panel off the match, once per jump and
/// window size, so that a panel the user opens again stays.
pub fn place(app: &Entity<YeduApp>, page: Bounds<Pixels>, drawer: Pixels, cx: &mut App) {
    let this = app.read(cx);
    if this.reader_search_active_hit.is_none() {
        return;
    }
    let now = Placed {
        jump: this.reader_search_jumps,
        page,
        drawer,
        layout: this.reader_layout,
    };
    if this.reader_search_placed == Some(now) {
        return;
    }
    let rects = this.reader_search_rects.borrow();
    let Some(&(first, clip)) = rects.first() else {
        return;
    };
    let word: Vec<Bounds<Pixels>> = rects
        .iter()
        .map(|(rect, clip)| rect.intersect(clip))
        .filter(|r| r.size.width > px(0.0) && r.size.height > px(0.0))
        .collect();
    drop(rects);
    // A jump goes to the start of the paragraph; the match may be far below it.
    let scroll = (word.is_empty() && this.reader_search_scrolled != now.jump)
        .then(|| this.reader_scroll_list.as_ref().map(|(_, s)| s.clone()))
        .flatten();
    if word.is_empty() && scroll.is_none() {
        return;
    }
    let app = app.clone();
    // Not while painting: a change then would not be drawn.
    cx.defer(move |cx| {
        app.update(cx, |this, cx| {
            if let Some(list) = scroll {
                this.reader_search_scrolled = now.jump;
                list.scroll_by(first.top() - clip.top() - clip.size.height * 0.4);
            } else {
                this.reader_search_placed = Some(now);
                this.reader_search_panel = this.reader_search_panel.clear_of(&word, page, drawer);
            }
            cx.notify();
        });
    });
}

impl YeduApp {
    /// Open the search panel, or close it if it is open.
    pub fn toggle_reader_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = !self.reader_search_open;
        self.close_reader_overlays();
        self.reader_search_open = open;
        self.reader_search_panel = SearchPanel::default();
        if open {
            self.reader_search_input.read(cx).focus(window);
        } else {
            self.focus_handle.focus(window);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::SearchPanel::{self, *};
    use gpui::{Bounds, Pixels, point, px, size};

    fn at(x: f32, y: f32) -> [Bounds<Pixels>; 1] {
        [Bounds::new(point(px(x), px(y)), size(px(40.0), px(20.0)))]
    }

    fn placed(from: SearchPanel, x: f32, y: f32, width: f32) -> SearchPanel {
        let page = Bounds::new(point(px(0.0), px(44.0)), size(px(width), px(900.0)));
        from.clear_of(&at(x, y), page, px(380.0))
    }

    #[test]
    fn the_panel_changes_sides_only_when_it_hides_the_match() {
        assert_eq!(placed(Right, 300.0, 400.0, 1200.0), Right);
        assert_eq!(placed(Right, 900.0, 400.0, 1200.0), Left);
        // It stays there while it is clear, and goes back when it is not.
        assert_eq!(placed(Left, 600.0, 400.0, 1200.0), Left);
        assert_eq!(placed(Left, 200.0, 400.0, 1200.0), Right);
    }

    #[test]
    fn a_match_under_both_sides_leaves_a_bar_away_from_it() {
        assert_eq!(placed(Right, 300.0, 100.0, 640.0), BarBottom);
        assert_eq!(placed(Right, 300.0, 800.0, 640.0), BarTop);
        // The bar stays a bar, and moves only for a match under it.
        assert_eq!(placed(BarTop, 20.0, 450.0, 640.0), BarTop);
        assert_eq!(placed(BarTop, 20.0, 60.0, 640.0), BarBottom);
    }

    #[test]
    fn a_match_over_the_whole_page_still_places_the_panel() {
        let page = Bounds::new(point(px(0.0), px(0.0)), size(px(600.0), px(900.0)));
        assert_eq!(Right.clear_of(&[page], page, px(380.0)), BarBottom);
    }
}
