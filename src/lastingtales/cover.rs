//! Cover image preparation for `POST /api/v1/suggestions`.
//!
//! LastingTales accepts WebP or JPEG up to 250 KB (256,000 bytes), each side
//! 1..=4000 px, and refuses multipart bodies over ~300 KB. The server does not
//! resize, so Yedu scales and compresses locally.

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use std::path::Path;

/// Maximum raw cover image size accepted by LastingTales (250 KiB = 256,000 bytes).
pub const MAX_COVER_BYTES: usize = 256_000;
/// Maximum allowed dimension per side.
pub const MAX_SIDE_PX: u32 = 4000;
/// Initial target max side for good cover clarity well under 250 KB.
const TARGET_LONG_EDGE: u32 = 1200;

#[derive(Clone, Debug)]
pub struct PreparedCover {
    pub bytes: Vec<u8>,
    pub filename: &'static str,
    pub content_type: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Extract raw cover bytes from a book's EPUB (if it has one), falling back to
/// the Library's saved large or small cover thumbnail if present.
pub fn extract_book_cover(book_path: &Path, book_id: &str) -> Option<Vec<u8>> {
    if let Ok(epub) = {
        let input = crate::settings::Settings::load().inputs_for(book_path, Some(book_id));
        hanstat_reading_core::epub::Epub::open(book_path, input.encoding, input.language)
    } && let Some(href) = epub.cover.as_deref()
        && let Some(bytes) = epub.read(href)
        && !bytes.is_empty()
    {
        return Some(bytes);
    }
    // A cover the user made is theirs. It is not sent.
    if crate::covers::store().wanted(book_id) != crate::covers::Wanted::Own {
        return None;
    }
    let large = crate::history::large_cover_path(book_id);
    if let Ok(bytes) = std::fs::read(&large)
        && !bytes.is_empty()
    {
        return Some(bytes);
    }
    let small = crate::history::cover_path(book_id);
    std::fs::read(&small).ok().filter(|b| !b.is_empty())
}

/// Decode `raw` image bytes, clamp dimensions to `1..=4000` px per side, and
/// encode as JPEG guaranteed to be `<= 256,000` bytes.
pub fn prepare_cover(raw: &[u8]) -> Result<PreparedCover, String> {
    let img =
        image::load_from_memory(raw).map_err(|e| format!("Could not read cover image: {e}"))?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err("Cover image has zero width or height.".to_owned());
    }

    // Start by capping the longest edge to TARGET_LONG_EDGE (and always <= MAX_SIDE_PX).
    let cap = TARGET_LONG_EDGE.min(MAX_SIDE_PX);
    let mut current = if w > cap || h > cap {
        img.resize(cap, cap, FilterType::Lanczos3)
    } else {
        img
    };

    for scale_step in 0..5 {
        if scale_step > 0 {
            let nw = ((current.width() as f32) * 0.75).round().max(1.0) as u32;
            let nh = ((current.height() as f32) * 0.75).round().max(1.0) as u32;
            current = current.resize_exact(nw, nh, FilterType::Lanczos3);
        }
        let rgb = current.to_rgb8();
        for quality in [85u8, 75, 65, 55, 45, 35] {
            let mut out = Vec::new();
            let mut enc = JpegEncoder::new_with_quality(&mut out, quality);
            enc.encode_image(&rgb)
                .map_err(|e| format!("Could not encode cover JPEG: {e}"))?;
            if out.len() <= MAX_COVER_BYTES {
                return Ok(PreparedCover {
                    bytes: out,
                    filename: "cover.jpg",
                    content_type: "image/jpeg",
                    width: rgb.width(),
                    height: rgb.height(),
                });
            }
        }
    }

    Err("Could not compress cover image under 250 KB.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};

    #[test]
    fn compresses_large_noisy_image_under_limit() {
        // 1600x2200 high-entropy image that exceeds 250 KB at default quality.
        let mut img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::new(1600, 2200);
        for (x, y, px) in img.enumerate_pixels_mut() {
            let h = x
                .wrapping_mul(2654435761)
                .wrapping_add(y.wrapping_mul(2246822519));
            *px = Rgb([
                (h & 0xff) as u8,
                ((h >> 8) & 0xff) as u8,
                ((h >> 16) & 0xff) as u8,
            ]);
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();

        let prepared = prepare_cover(&png).unwrap();
        assert!(prepared.bytes.len() <= MAX_COVER_BYTES);
        assert!(prepared.bytes.starts_with(&[0xFF, 0xD8, 0xFF]));
        assert!((1..=MAX_SIDE_PX).contains(&prepared.width));
        assert!((1..=MAX_SIDE_PX).contains(&prepared.height));
    }
}
