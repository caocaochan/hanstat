//! Sizes of pictures, so that a card doesn't jump when they arrive, and
//! drawings (`svg`), which neither app can draw itself.

use super::formula::Fonts;
use resvg::{tiny_skia, usvg};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

/// A drawn picture: RGBA, colours multiplied by alpha.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Bigger drawings aren't read.
const MAX_SVG: u64 = 8 << 20;
/// Nor drawn larger than this, in pixels each way.
const MAX_SIDE: f32 = 4096.0;

/// Width and height, 0 if unknown, and what the file really is.
pub(crate) fn size(file: &Path, ending: &str) -> (u32, u32, String) {
    let mut head = vec![];
    let read = File::open(file).and_then(|f| f.take(4096).read_to_end(&mut head));
    if read.is_err() {
        return (0, 0, ending.into());
    }
    use imagesize::ImageType;
    let real = match imagesize::image_type(&head) {
        Ok(ImageType::Png) => "png",
        Ok(ImageType::Jpeg) => "jpg",
        Ok(ImageType::Gif) => "gif",
        Ok(ImageType::Webp) => "webp",
        Ok(ImageType::Bmp) => "bmp",
        _ => {
            let text = String::from_utf8_lossy(&head);
            if text.contains("<svg") || ending == "svg" {
                let (w, h) = svg_size(&text);
                return (w, h, "svg".into());
            }
            ending
        }
    };
    let (w, h) = imagesize::size(file).map_or((0, 0), |s| (s.width as u32, s.height as u32));
    (w, h, real.into())
}

pub(crate) fn svg_size(head: &str) -> (u32, u32) {
    let Some(tag) = head
        .split_once("<svg")
        .and_then(|(_, t)| t.split_once('>'))
        .map(|t| t.0)
    else {
        return (0, 0);
    };
    let get = |name: &str| {
        let mut rest = tag;
        loop {
            let (before, after) = rest.split_once(name)?;
            rest = after;
            let value = after.trim_start().strip_prefix('=').map(str::trim_start);
            if let (true, Some(v)) = (before.ends_with(char::is_whitespace), value) {
                let quote = v.chars().next()?;
                if matches!(quote, '"' | '\'') {
                    return v[1..].split(quote).next();
                }
                return v
                    .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
                    .next();
            }
        }
    };
    let number = |s: &str| {
        let s = s.trim().trim_end_matches("px");
        s.parse::<f32>().ok().filter(|n| *n >= 1.0 && *n < 1e5)
    };
    if let (Some(w), Some(h)) = (
        get("width").and_then(number),
        get("height").and_then(number),
    ) {
        return (w.round() as u32, h.round() as u32);
    }
    let parts: Vec<f32> = get("viewBox")
        .unwrap_or_default()
        .split([' ', ','])
        .filter_map(number)
        .collect();
    match parts[..] {
        [.., w, h] => (w.round() as u32, h.round() as u32),
        _ => (0, 0),
    }
}

/// Without files or addresses a drawing names: it comes from a deck.
pub(super) fn options(fonts: &Fonts) -> usvg::Options<'static> {
    let mut o = usvg::Options {
        fontdb: fonts.db.clone(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    if let Some(name) = &fonts.name {
        o.font_family.clone_from(name);
    }
    o
}

pub(super) fn paint(svg: &[u8], fonts: &Fonts, wide: f32) -> Option<Image> {
    let tree = usvg::Tree::from_data(svg, &options(fonts)).ok()?;
    let size = tree.size();
    let scale = (wide / size.width())
        .min(MAX_SIDE / size.width())
        .min(MAX_SIDE / size.height());
    let (w, h) = (size.width() * scale, size.height() * scale);
    let mut map = tiny_skia::Pixmap::new(w.ceil().max(1.0) as u32, h.ceil().max(1.0) as u32)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut map.as_mut(),
    );
    Some(Image {
        width: map.width(),
        height: map.height(),
        pixels: map.take(),
    })
}

/// A drawing, `width` pixels wide.
pub fn svg(file: &Path, width: u32, fonts: &Arc<Fonts>) -> Option<Image> {
    if file.metadata().ok()?.len() > MAX_SVG {
        return None;
    }
    let data = std::fs::read(file).ok()?;
    let fonts = fonts.clone();
    let draw = move || paint(&data, &fonts, width.max(1) as f32);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(draw)).ok()?
}

#[cfg(test)]
mod tests {
    use super::svg_size;

    #[test]
    fn reads_the_size_of_drawings() {
        assert_eq!(svg_size("<svg width='12' height=\"9px\">"), (12, 9));
        assert_eq!(
            svg_size("<?xml?><svg stroke-width=\"3\" viewBox=\"0 0 640 480.4\" >"),
            (640, 480)
        );
        assert_eq!(svg_size("<svg width=\"100%\">"), (0, 0));
    }
}
