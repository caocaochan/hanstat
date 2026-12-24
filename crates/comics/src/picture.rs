//! Page pictures: what a file really is, its size, and its pixels.

mod avif;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use std::io::Cursor;

/// A page larger than this is refused. A long strip of 800 by 60 000 fits.
const MAX_SIDE: u32 = 65_535;
const MAX_PIXELS: u64 = 100_000_000;
/// What a decoder may allocate besides the picture itself.
const MAX_WORK: usize = 1 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    /// Read by the `image` crate.
    Common(ImageFormat),
    Jxl,
    Avif,
}

/// By content: names are often wrong.
fn format(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(&[0xFF, 0x0A]) || bytes.starts_with(b"\0\0\0\x0cJXL \r\n\x87\n") {
        return Some(Format::Jxl);
    }
    if bytes.get(4..8) == Some(b"ftyp") {
        let brands = &bytes[8..bytes.len().min(64)];
        let avif = brands
            .as_chunks::<4>()
            .0
            .iter()
            .any(|b| b == b"avif" || b == b"avis");
        return avif.then_some(Format::Avif);
    }
    match image::guess_format(bytes).ok()? {
        f @ (ImageFormat::Jpeg
        | ImageFormat::Png
        | ImageFormat::WebP
        | ImageFormat::Gif
        | ImageFormat::Bmp) => Some(Format::Common(f)),
        _ => None,
    }
}

fn known(bytes: &[u8]) -> Result<Format, String> {
    format(bytes).ok_or_else(|| "This is not a picture 夜读 can read.".to_owned())
}

fn allowed(width: u32, height: u32) -> Result<(u32, u32), String> {
    if width == 0 || height == 0 {
        return Err("This picture is empty.".into());
    }
    if width.max(height) > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(format!("This picture is too large ({width} × {height})."));
    }
    Ok((width, height))
}

fn damaged(e: impl std::fmt::Display) -> String {
    format!("This picture is damaged ({e}).")
}

/// Decoders must not take the app down with them.
fn guarded<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err("This picture is damaged.".into()))
}

fn common(bytes: &[u8], format: ImageFormat) -> Result<impl ImageDecoder + '_, String> {
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .map_err(damaged)?;
    let (w, h) = decoder.dimensions();
    allowed(w, h)?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_WORK as u64);
    decoder.set_limits(limits).map_err(damaged)?;
    Ok(decoder)
}

fn jxl(bytes: &[u8]) -> Result<jxl_oxide::JxlImage, String> {
    let image = jxl_oxide::JxlImage::builder()
        .alloc_tracker(jxl_oxide::AllocTracker::with_limit(2 * MAX_WORK))
        .read(Cursor::new(bytes))
        .map_err(damaged)?;
    allowed(image.width(), image.height())?;
    Ok(image)
}

/// Width and height as shown, without decoding the picture.
pub fn size(bytes: &[u8]) -> Result<(u32, u32), String> {
    let format = known(bytes)?;
    guarded(|| match format {
        Format::Common(f) => {
            let mut decoder = common(bytes, f)?;
            let (w, h) = decoder.dimensions();
            Ok(match orientation(&mut decoder) {
                o if turned(o) => (h, w),
                _ => (w, h),
            })
        }
        Format::Jxl => jxl(bytes).map(|i| (i.width(), i.height())),
        Format::Avif => avif::size(bytes),
    })
}

fn orientation(decoder: &mut impl ImageDecoder) -> image::metadata::Orientation {
    decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms)
}

fn turned(o: image::metadata::Orientation) -> bool {
    use image::metadata::Orientation::*;
    matches!(o, Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH)
}

/// The picture; the first frame of an animation.
pub fn decode(bytes: &[u8]) -> Result<RgbaImage, String> {
    let format = known(bytes)?;
    guarded(|| match format {
        Format::Common(f) => {
            let mut decoder = common(bytes, f)?;
            let turn = orientation(&mut decoder);
            let mut image = DynamicImage::from_decoder(decoder).map_err(damaged)?;
            image.apply_orientation(turn);
            Ok(image.into_rgba8())
        }
        Format::Jxl => {
            let image = jxl(bytes)?;
            let frame = image.render_frame(0).map_err(damaged)?;
            let mut stream = frame.stream();
            let (w, h, channels) = (stream.width(), stream.height(), stream.channels() as usize);
            let mut samples = vec![0u8; w as usize * h as usize * channels];
            stream.write_to_buffer(&mut samples);
            let pixels = samples
                .chunks_exact(channels)
                .flat_map(|p| match *p {
                    [g] => [g, g, g, 255],
                    [g, a] => [g, g, g, a],
                    [r, g, b] => [r, g, b, 255],
                    // Extra channels past alpha are not colour.
                    [r, g, b, a, ..] => [r, g, b, a],
                    [] => [0; 4],
                })
                .collect();
            RgbaImage::from_raw(w, h, pixels).ok_or_else(|| damaged("size"))
        }
        Format::Avif => avif::decode(bytes),
    })
}

/// Pixels that something else has decoded.
pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<RgbaImage, String> {
    RgbaImage::from_raw(width, height, rgba).ok_or_else(|| damaged("size"))
}

/// A decoded page on white, as it is printed.
pub fn on_white(mut image: RgbaImage) -> RgbaImage {
    for px in image.pixels_mut() {
        let a = u32::from(px.0[3]);
        if a < 255 {
            for c in &mut px.0[..3] {
                *c = ((u32::from(*c) * a + 255 * (255 - a)) / 255) as u8;
            }
            px.0[3] = 255;
        }
    }
    image
}

/// Red, green and blue alone, for text recognition.
pub fn rgb(image: &RgbaImage) -> Vec<u8> {
    let mut out = Vec::with_capacity(image.as_raw().len() / 4 * 3);
    for px in image.as_raw().as_chunks::<4>().0 {
        out.extend_from_slice(&px[..3]);
    }
    out
}

/// A page `width` wide, cut into rows of `row` for a graphics card that takes
/// blue first. Not `sharp` is several times faster.
pub fn bgra_tiles(image: &RgbaImage, width: u32, row: u32, sharp: bool) -> (u32, Vec<RgbaImage>) {
    let width = width.clamp(1, image.width().max(1));
    let (w, h) = (u64::from(image.width().max(1)), u64::from(image.height()));
    let height = ((h * u64::from(width) + w / 2) / w).max(1) as u32;
    let scaled = if width == image.width() {
        None
    } else if sharp {
        let filter = image::imageops::FilterType::Lanczos3;
        Some(image::imageops::resize(image, width, height, filter))
    } else {
        Some(image::imageops::thumbnail(image, width, height))
    };
    let source = scaled.as_ref().unwrap_or(image);
    let line = width as usize * 4;
    let tiles = source
        .as_raw()
        .chunks(line * row as usize)
        .filter_map(|part| {
            let mut part = part.to_vec();
            for px in part.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            RgbaImage::from_raw(width, (part.len() / line) as u32, part)
        })
        .collect();
    (height, tiles)
}

/// A small JPEG for the shelf, no larger than `width` by `height`.
pub fn thumbnail(image: &RgbaImage, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let scale = (f64::from(width) / f64::from(image.width()))
        .min(f64::from(height) / f64::from(image.height()))
        .min(1.0);
    let side = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
    let small = image::imageops::thumbnail(image, side(image.width()), side(image.height()));
    // Transparent parts of a page are paper.
    let rgb = image::RgbImage::from_fn(small.width(), small.height(), |x, y| {
        let [r, g, b, a] = small.get_pixel(x, y).0;
        let over = |c: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255) as u8;
        image::Rgb([over(r), over(g), over(b)])
    });
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
        .encode_image(&rgb)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A PNG whose left half is red and right half is blue.
    pub fn png(width: u32, height: u32) -> Vec<u8> {
        let image = RgbaImage::from_fn(width, height, |x, _| {
            image::Rgba(if x < width / 2 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            })
        });
        let mut out = Cursor::new(Vec::new());
        image.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn sizes_pixels_and_thumbnails() {
        let bytes = png(40, 20);
        assert_eq!(size(&bytes), Ok((40, 20)));
        let page = decode(&bytes).unwrap();
        assert_eq!(page.get_pixel(0, 0).0, [255, 0, 0, 255]);
        let small = thumbnail(&page, 10, 10).unwrap();
        assert_eq!(size(&small), Ok((10, 5)));
        assert_eq!(size(&thumbnail(&page, 400, 400).unwrap()), Ok((40, 20)));
    }

    #[test]
    fn bad_pictures_are_errors() {
        let bytes = png(40, 20);
        assert!(decode(&bytes[..bytes.len() / 2]).is_err());
        assert!(decode(b"<html>").is_err() && decode(&[]).is_err());
        assert!(decode(b"\xFF\x0Anonsense").is_err());
        assert!(decode(b"\0\0\0\x20ftypavif\0\0\0\0avifmif1").is_err());
        // A PNG that claims 100 000 by 100 000 pixels.
        let mut bomb = bytes;
        for at in [16, 20] {
            bomb[at..at + 4].copy_from_slice(&100_000u32.to_be_bytes());
        }
        assert!(size(&bomb).is_err() && decode(&bomb).is_err());
    }

    /// `YEDU_PICTURES`: a folder with real files of every format.
    #[test]
    #[ignore = "needs a folder of pictures"]
    fn real_files_decode() {
        let dir = std::env::var("YEDU_PICTURES").unwrap();
        for file in std::fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            let start = std::time::Instant::now();
            let page = decode(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let took = start.elapsed();
            assert_eq!(size(&bytes).unwrap(), page.dimensions());
            let (w, h) = page.dimensions();
            println!(
                "{} {w}×{h} {took:?} corner {:?} middle {:?}",
                path.file_name().unwrap().display(),
                page.get_pixel(2, 2).0,
                page.get_pixel(w / 2, h / 2).0
            );
        }
    }
}
