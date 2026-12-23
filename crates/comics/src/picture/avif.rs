//! AVIF through rav1d, a Rust port of dav1d that keeps its C interface.

use super::{allowed, damaged};
use image::RgbaImage;
use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::{
    DAV1D_MC_BT709, DAV1D_MC_BT2020_CL, DAV1D_MC_BT2020_NCL, DAV1D_MC_IDENTITY,
    DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420, DAV1D_PIXEL_LAYOUT_I422,
};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib::{
    dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_get_picture,
    dav1d_open, dav1d_picture_unref, dav1d_send_data,
};
use std::mem::MaybeUninit;
use std::ptr::NonNull;

fn parse(bytes: &[u8]) -> Result<(avif_parse::AvifData, (u32, u32)), String> {
    let file = avif_parse::read_avif(&mut &bytes[..]).map_err(damaged)?;
    let meta = file.primary_item_metadata().map_err(damaged)?;
    let size = allowed(meta.max_frame_width.get(), meta.max_frame_height.get())?;
    Ok((file, size))
}

pub fn size(bytes: &[u8]) -> Result<(u32, u32), String> {
    parse(bytes).map(|(_, size)| size)
}

pub fn decode(bytes: &[u8]) -> Result<RgbaImage, String> {
    let (file, _) = parse(bytes)?;
    let colour = Frame::decode(&file.primary_item)?;
    let (w, h) = allowed(colour.width() as u32, colour.height() as u32)?;
    let alpha = match &file.alpha_item {
        Some(data) => Some(Frame::decode(data)?).filter(|a| a.same_size(&colour)),
        None => None,
    };
    let mut pixels = Vec::with_capacity(w as usize * h as usize * 4);
    let to_rgb = colour.to_rgb();
    let to_alpha = alpha.as_ref().map(|a| (a, a.luma_range()));
    for y in 0..h as usize {
        for x in 0..w as usize {
            let [r, g, b] = to_rgb(colour.samples(x, y));
            let a = to_alpha.as_ref().map_or(255, |(a, (low, high))| {
                byte((a.samples(x, y)[0] - low) / (high - low))
            });
            pixels.extend([r, g, b, a]);
        }
    }
    RgbaImage::from_raw(w, h, pixels).ok_or_else(|| damaged("size"))
}

fn byte(v: f32) -> u8 {
    (v * 255.0 + 0.5) as u8
}

/// One decoded picture, freed on drop.
struct Frame {
    picture: Dav1dPicture,
}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: a picture from `dav1d_get_picture`, released once.
        unsafe { dav1d_picture_unref(Some(NonNull::from(&mut self.picture))) }
    }
}

struct Decoder(Option<Dav1dContext>);

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: opened by `dav1d_open`, closed once.
        unsafe { dav1d_close(Some(NonNull::from(&mut self.0))) }
    }
}

impl Frame {
    fn decode(data: &[u8]) -> Result<Self, String> {
        if data.is_empty() {
            return Err(damaged("no data"));
        }
        // SAFETY: dav1d's documented sequence: default settings, open, one
        // buffer made by it and filled here, then pictures until it has none.
        // `Decoder` and `Frame` release what succeeded on every path.
        unsafe {
            let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
            dav1d_default_settings(NonNull::from(&mut settings).cast());
            let settings = settings.assume_init_mut();
            let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
            settings.n_threads = cores.min(8) as _;
            settings.max_frame_delay = 1;
            settings.frame_size_limit = super::MAX_PIXELS as _;
            let mut decoder = Decoder(None);
            let opened = dav1d_open(
                Some(NonNull::from(&mut decoder.0)),
                Some(NonNull::from(settings)),
            );
            let context = decoder.0.filter(|_| opened.0 == 0);
            let context = context.ok_or("AVIF pictures cannot be read here.")?;

            let mut buffer = Dav1dData::default();
            let room = dav1d_data_create(Some(NonNull::from(&mut buffer)), data.len());
            let room = NonNull::new(room).ok_or("Not enough memory for this picture.")?;
            room.as_ptr()
                .copy_from_nonoverlapping(data.as_ptr(), data.len());

            // A layered picture comes in several versions; the last is whole.
            let mut last: Option<Frame> = None;
            let mut take = || {
                let mut picture = Dav1dPicture::default();
                let got = dav1d_get_picture(Some(context), Some(NonNull::from(&mut picture)));
                let frame = Frame { picture };
                (got.0 == 0).then(|| last = Some(frame)).is_some()
            };
            let sent = loop {
                let sent = dav1d_send_data(Some(context), Some(NonNull::from(&mut buffer)));
                if sent.0 == 0 || !take() {
                    break sent.0;
                }
            };
            dav1d_data_unref(Some(NonNull::from(&mut buffer)));
            if sent == 0 {
                while take() {}
            }
            last.ok_or_else(|| damaged("AV1"))
        }
    }

    fn width(&self) -> usize {
        self.picture.p.w as usize
    }

    fn height(&self) -> usize {
        self.picture.p.h as usize
    }

    fn same_size(&self, other: &Self) -> bool {
        (self.width(), self.height()) == (other.width(), other.height())
    }

    /// Luma and both chroma samples of a pixel, as stored.
    fn samples(&self, x: usize, y: usize) -> [f32; 3] {
        let (sx, sy) = match self.picture.p.layout {
            DAV1D_PIXEL_LAYOUT_I420 => (1, 1),
            DAV1D_PIXEL_LAYOUT_I422 => (1, 0),
            _ => (0, 0),
        };
        let luma = self.sample(0, x, y);
        if self.picture.p.layout == DAV1D_PIXEL_LAYOUT_I400 {
            return [luma, 0.0, 0.0];
        }
        [
            luma,
            self.sample(1, x >> sx, y >> sy),
            self.sample(2, x >> sx, y >> sy),
        ]
    }

    fn sample(&self, plane: usize, x: usize, y: usize) -> f32 {
        let Some(data) = self.picture.data[plane] else {
            return 0.0;
        };
        let row = self.picture.stride[usize::from(plane > 0)] * y as isize;
        // SAFETY: `x` and `y` are inside the plane: callers stay within the
        // picture's size, halved as its layout says. Rows are `stride` bytes
        // apart, samples one or two bytes.
        unsafe {
            let row = data.as_ptr().cast::<u8>().offset(row);
            if self.picture.p.bpc == 8 {
                f32::from(*row.add(x))
            } else {
                f32::from(row.cast::<u16>().add(x).read())
            }
        }
    }

    fn full_range(&self) -> bool {
        // SAFETY: the header lives as long as the picture.
        self.picture
            .seq_hdr
            .is_some_and(|h| unsafe { h.as_ref() }.color_range != 0)
    }

    /// The samples for black and white.
    fn luma_range(&self) -> (f32, f32) {
        let step = (1u32 << (self.picture.p.bpc - 8)) as f32;
        if self.full_range() {
            (0.0, 256.0 * step - 1.0)
        } else {
            (16.0 * step, 235.0 * step)
        }
    }

    /// Stored samples to 8-bit colour, by the picture's own matrix.
    fn to_rgb(&self) -> impl Fn([f32; 3]) -> [u8; 3] + use<> {
        // SAFETY: as in `full_range`.
        let matrix = self.picture.seq_hdr.map(|h| unsafe { h.as_ref() }.mtrx);
        let (low, high) = self.luma_range();
        let step = (1u32 << (self.picture.p.bpc - 8)) as f32;
        let middle = 128.0 * step;
        let chroma = if self.full_range() {
            high
        } else {
            224.0 * step
        };
        let grey = self.picture.p.layout == DAV1D_PIXEL_LAYOUT_I400;
        let identity = matrix == Some(DAV1D_MC_IDENTITY);
        let (kr, kb) = match matrix {
            Some(DAV1D_MC_BT709) => (0.2126, 0.0722),
            Some(DAV1D_MC_BT2020_NCL | DAV1D_MC_BT2020_CL) => (0.2627, 0.0593),
            _ => (0.299, 0.114),
        };
        move |[y, u, v]| {
            let level = |s: f32| (s - low) / (high - low);
            if grey {
                return [byte(level(y)); 3];
            }
            if identity {
                return [byte(level(v)), byte(level(y)), byte(level(u))];
            }
            let (y, cb, cr) = (level(y), (u - middle) / chroma, (v - middle) / chroma);
            let r = y + 2.0 * (1.0 - kr) * cr;
            let b = y + 2.0 * (1.0 - kb) * cb;
            let g = (y - kr * r - kb * b) / (1.0 - kr - kb);
            [byte(r), byte(g), byte(b)]
        }
    }
}
