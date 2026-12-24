//! The picture on an Anki card: the panel its word was found in.

use crate::text::Rect;
use crate::web::View;
use crate::{drawn, panels, picture};
use image::RgbaImage;

/// Cards are looked at on phones, and every picture is synced.
const SIDE: u32 = 1000;
/// How high the part is that stands for a panel nobody found, in page widths.
const AROUND: f32 = 1.5;

/// `text` with the panel it is in, or with what is above and below it.
fn part(frames: &[Rect], text: &Rect, page: &Rect) -> Rect {
    let (x, y) = ((text.x0 + text.x1) / 2.0, (text.y0 + text.y1) / 2.0);
    let part = panels::frame_at(frames, x, y).unwrap_or_else(|| {
        let high = (page.width() * AROUND).min(page.height());
        let top = (y - high / 2.0).clamp(page.y0, page.y1 - high);
        Rect::new(page.x0, top, page.x1, top + high)
    });
    // A balloon may stick out of its panel.
    let part = part.union(text);
    Rect::new(
        part.x0.max(page.x0),
        part.y0.max(page.y0),
        part.x1.min(page.x1),
        part.y1.min(page.y1),
    )
}

fn cut(image: &RgbaImage, part: Rect, by: f32) -> Result<Vec<u8>, String> {
    let start = |v: f32| (v * by).floor().max(0.0) as u32;
    let (x, y) = (start(part.x0), start(part.y0));
    let w = ((part.x1 * by).ceil() as u32).min(image.width());
    let h = ((part.y1 * by).ceil() as u32).min(image.height());
    if w <= x || h <= y {
        return Err("The panel is not on the page.".into());
    }
    let panel = image::imageops::crop_imm(image, x, y, w - x, h - y).to_image();
    picture::thumbnail(&panel, SIDE, SIDE)
}

/// The panel around `text` on a page of a comic file, as JPEG. `frames` are
/// the page's panels if they are known.
pub fn of_page(page: &RgbaImage, frames: Option<&[Rect]>, text: &Rect) -> Result<Vec<u8>, String> {
    let (w, h) = page.dimensions();
    let found = frames.is_none().then(|| panels::frames(w, h, page));
    let frames = frames.or(found.as_deref()).unwrap_or_default();
    let whole = Rect::new(0.0, 0.0, w as f32, h as f32);
    cut(page, part(frames, text, &whole), 1.0)
}

/// The same on a website: `photo` is all of `view`, whose pictures are where
/// the page says. `text` is in the page's own pixels.
pub fn of_view(photo: &RgbaImage, view: &View, text: &Rect) -> Result<Vec<u8>, String> {
    let (w, h) = photo.dimensions();
    let screen = Rect::new(0.0, 0.0, view.width, view.height);
    let on = view.pictures.iter().filter_map(|p| p.seen(&screen));
    let (x, y) = ((text.x0 + text.x1) / 2.0, (text.y0 + text.y1) / 2.0);
    let on = on.filter(|r| r.contains(x, y));
    let on = on.min_by(|a, b| a.area().total_cmp(&b.area()));
    let frames = drawn::frames(view, w, h, photo);
    // A panel that goes on in the next slice of a strip counts as found.
    let whole = if panels::frame_at(&frames, x, y).is_some() {
        screen
    } else {
        on.unwrap_or(screen)
    };
    let by = w as f32 / view.width.max(1.0);
    cut(photo, part(&frames, text, &whole), by)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::{Message, message};

    /// White, with shaded boxes.
    fn page(width: u32, height: u32, boxes: &[[u32; 4]]) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            let inside = |b: &&[u32; 4]| (b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y);
            let grey = match boxes.iter().find(inside) {
                Some(_) if (x + y) % 9 < 4 => 40,
                Some(_) => 150,
                None => 255,
            };
            image::Rgba([grey, grey, grey, 255])
        })
    }

    fn near(jpeg: &[u8], width: u32, height: u32) {
        let (w, h) = picture::size(jpeg).unwrap();
        let close = w.abs_diff(width) < 16 && h.abs_diff(height) < 16;
        assert!(close, "{w} × {h} instead of {width} × {height}");
    }

    #[test]
    fn the_panel_around_a_word_goes_on_its_card() {
        let page = page(800, 1200, &[[40, 40, 760, 540], [40, 600, 760, 1160]]);
        let text = Rect::new(100.0, 100.0, 200.0, 300.0);
        near(&of_page(&page, None, &text).unwrap(), 720, 500);
        // A balloon over the edge stays whole.
        let over = Rect::new(100.0, 100.0, 200.0, 590.0);
        near(&of_page(&page, None, &over).unwrap(), 720, 550);
        // No panels: the page, or what is around the word in a long strip.
        near(&of_page(&page, Some(&[]), &text).unwrap(), 667, 1000);
        let strip = RgbaImage::from_pixel(600, 9000, image::Rgba([255; 4]));
        let low = Rect::new(100.0, 8900.0, 200.0, 8950.0);
        near(&of_page(&strip, Some(&[]), &low).unwrap(), 600, 900);
    }

    #[test]
    fn a_website_gives_its_panel_too() {
        let sent = r#"{"k":"view","w":400,"h":800,"d":2,"pics":[["*a/1/400x500",0,-100,400,500],["*a/2/400x600",0,400,400,600]]}"#;
        let Some(Message::View(view)) = message(sent) else {
            panic!()
        };
        // Twice as many pixels as the page counts; the panel crosses slices.
        let photo = page(800, 1600, &[[80, 600, 720, 1200]]);
        let text = Rect::new(100.0, 350.0, 200.0, 380.0);
        near(&of_view(&photo, &view, &text).unwrap(), 640, 600);
        // Beside it only that slice.
        let above = Rect::new(100.0, 100.0, 200.0, 130.0);
        near(&of_view(&photo, &view, &above).unwrap(), 800, 800);
    }
}
