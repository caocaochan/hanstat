//! Where a comic's pages are on an Android screen: `hanstat_comics::pages`,
//! as on the desktop.

use crate::comics::ComicRect;
use hanstat_comics::pages::{self, Fit, Size, Strip, View};
use hanstat_comics::panels;
use hanstat_comics::text::Rect;
use std::sync::Arc;

/// A page's picture; 0 × 0 while it is not known.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ComicSize {
    pub width: u32,
    pub height: u32,
}

impl From<Size> for ComicSize {
    fn from(size: Size) -> Self {
        let (width, height) = size.unwrap_or((0, 0));
        Self { width, height }
    }
}

impl From<ComicSize> for Size {
    fn from(s: ComicSize) -> Self {
        (s.width > 0 && s.height > 0).then_some((s.width, s.height))
    }
}

fn sizes(sizes: Vec<ComicSize>) -> Vec<Size> {
    sizes.into_iter().map(Size::from).collect()
}

/// Pages shown together: the first and how many.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ComicGroup {
    pub first: u32,
    pub count: u32,
}

#[uniffi::export]
pub fn comic_groups(pages: Vec<ComicSize>, spread: bool, shift: bool) -> Vec<ComicGroup> {
    pages::groups(&sizes(pages), spread, shift)
        .into_iter()
        .map(|g| ComicGroup {
            first: g.start as u32,
            count: g.len() as u32,
        })
        .collect()
}

/// Pages side by side, in picture pixels.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicSheet {
    pub width: f32,
    pub height: f32,
    pub pages: Vec<ComicRect>,
}

/// An unknown page counts as 1000 × 1500.
#[uniffi::export]
pub fn comic_sheet(pages: Vec<ComicSize>, right_to_left: bool) -> ComicSheet {
    let known: Vec<(u32, u32)> = sizes(pages)
        .into_iter()
        .map(|s| s.unwrap_or((1000, 1500)))
        .collect();
    let ((width, height), places) = pages::side_by_side(&known, right_to_left);
    ComicSheet {
        width,
        height,
        pages: places.into_iter().map(ComicRect::from).collect(),
    }
}

/// `screen = picture * scale + (x, y)`.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ComicView {
    pub scale: f32,
    pub x: f32,
    pub y: f32,
}

impl From<View> for ComicView {
    fn from(v: View) -> Self {
        Self {
            scale: v.scale,
            x: v.x,
            y: v.y,
        }
    }
}

impl From<ComicView> for View {
    fn from(v: ComicView) -> Self {
        Self {
            scale: v.scale,
            x: v.x,
            y: v.y,
        }
    }
}

/// A sheet on a screen of `screen_width` × `screen_height`.
#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct ComicFrame {
    pub width: f32,
    pub height: f32,
    pub screen_width: f32,
    pub screen_height: f32,
}

/// `fit` is `page`, `width`, `height` or `original`.
#[uniffi::export]
pub fn comic_view_fitted(frame: ComicFrame, fit: String, right_to_left: bool) -> ComicView {
    let content = (frame.width, frame.height);
    let screen = (frame.screen_width, frame.screen_height);
    View::fitted(Fit::from_tag(&fit), content, screen, 1.0, right_to_left).into()
}

/// Moved by `dx`, `dy`, as far as the page goes.
#[uniffi::export]
pub fn comic_view_moved(view: ComicView, frame: ComicFrame, dx: f32, dy: f32) -> ComicView {
    let content = (frame.width, frame.height);
    let screen = (frame.screen_width, frame.screen_height);
    View::from(view).moved(content, screen, dx, dy).into()
}

/// Zoomed to `scale`; what is at `x`, `y` on the screen stays there.
#[uniffi::export]
pub fn comic_view_zoomed(
    view: ComicView,
    frame: ComicFrame,
    x: f32,
    y: f32,
    scale: f32,
) -> ComicView {
    let content = (frame.width, frame.height);
    let screen = (frame.screen_width, frame.screen_height);
    View::from(view)
        .zoomed(content, screen, (x, y), scale)
        .into()
}

/// `part` of the page as large as the screen allows, at most `most`.
#[uniffi::export]
pub fn comic_view_on(part: ComicRect, frame: ComicFrame, most: f32) -> ComicView {
    let content = (frame.width, frame.height);
    let screen = (frame.screen_width, frame.screen_height);
    View::on(part.into(), content, screen, most).into()
}

/// On the way from one place to another, 0 to 1.
#[uniffi::export]
pub fn comic_view_towards(from: ComicView, to: ComicView, way: f32) -> ComicView {
    View::from(from).towards(to.into(), way).into()
}

/// The panel at a point of a page's picture.
#[uniffi::export]
pub fn comic_frame_at(frames: Vec<ComicRect>, x: f32, y: f32) -> Option<ComicRect> {
    let frames: Vec<Rect> = frames.into_iter().map(Rect::from).collect();
    panels::frame_at(&frames, x, y).map(ComicRect::from)
}

/// A long strip. Heights are in column widths.
#[derive(uniffi::Object)]
pub struct ComicStrip(Strip);

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct ComicPlace {
    pub page: u32,
    /// How far down the page, 0 to 1.
    pub offset: f32,
}

#[uniffi::export]
impl ComicStrip {
    #[uniffi::constructor]
    pub fn new(pages: Vec<ComicSize>) -> Arc<Self> {
        Arc::new(Self(Strip::new(&sizes(pages))))
    }

    pub fn height(&self) -> f64 {
        self.0.height()
    }

    pub fn top(&self, page: u32) -> f64 {
        self.0.top(page as usize)
    }

    pub fn place(&self, y: f64) -> ComicPlace {
        let (page, offset) = self.0.place(y);
        ComicPlace {
            page: page as u32,
            offset,
        }
    }

    pub fn at(&self, page: u32, offset: f32) -> f64 {
        self.0.at(page as usize, offset)
    }
}
