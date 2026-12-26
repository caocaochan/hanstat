//! Pictures and formulas of cards, decoded at the size they are shown.

use gpui::{App, Context, RenderImage, Window};
use hanstat_comics::picture as decoder;
use hanstat_review::card::formula::{self, Fonts};
use hanstat_review::card::picture;
use image::{Frame, RgbaImage, imageops};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// Kept at most; the ones not shown for the longest go first.
const PICTURES: usize = 40;
const FORMULAS: usize = 400;

#[derive(Clone)]
pub struct Formula {
    pub image: Arc<RenderImage>,
    /// In pixels of the screen.
    pub width: f32,
    pub height: f32,
    pub baseline: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Loading,
    Ready,
    Broken,
}

struct Kept {
    image: Option<Arc<RenderImage>>,
    state: State,
    used: u64,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct PictureKey {
    file: PathBuf,
    width: u32,
    blurred: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct FormulaKey {
    tex: String,
    display: bool,
    /// In tenths of a pixel.
    size: u32,
    color: u32,
    accent: u32,
}

#[derive(Default)]
pub struct Art {
    pictures: HashMap<PictureKey, Kept>,
    formulas: HashMap<FormulaKey, (Option<Formula>, u64)>,
    now: u64,
}

/// For what formulas and drawings write that the maths fonts lack.
pub fn fonts() -> &'static Arc<Fonts> {
    static FONTS: OnceLock<Arc<Fonts>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let known: &[&str] = if cfg!(windows) {
            &["msyh.ttc", "YuGothM.ttc", "malgun.ttf", "msjh.ttc"]
        } else if cfg!(target_os = "macos") {
            &[
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/System/Library/Fonts/AppleSDGothicNeo.ttc",
            ]
        } else {
            &[
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc",
                "/run/host/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            ]
        };
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let dir = Path::new(&windows).join("Fonts");
        let files = known.iter().map(|f| match cfg!(windows) {
            true => dir.join(f),
            false => PathBuf::from(f),
        });
        let files: Vec<PathBuf> = files.filter(|f| f.exists()).collect();
        Arc::new(Fonts::load(&files))
    })
}

/// GPUI takes blue first, and colours that aren't multiplied by alpha.
fn drawn(image: picture::Image) -> Option<RgbaImage> {
    let mut pixels = image.pixels;
    for px in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
        px.swap(0, 2);
    }
    RgbaImage::from_raw(image.width, image.height, pixels)
}

fn read(key: &PictureKey, svg: bool) -> Option<RgbaImage> {
    let image = if svg {
        drawn(picture::svg(&key.file, key.width, fonts())?)?
    } else {
        let bytes = std::fs::read(&key.file).ok()?;
        let image = decoder::decode(&bytes).ok()?;
        let (_, mut tiles) = decoder::bgra_tiles(&image, key.width, u32::MAX >> 8, true);
        tiles.pop().filter(|_| tiles.is_empty())?
    };
    if !key.blurred {
        return Some(image);
    }
    let (w, h) = image.dimensions();
    let small = |n: u32| (n * 24 / w.max(h)).max(2);
    let tiny = imageops::thumbnail(&image, small(w), small(h));
    let filter = imageops::FilterType::CatmullRom;
    Some(imageops::resize(
        &tiny,
        w.div_ceil(4),
        h.div_ceil(4),
        filter,
    ))
}

impl Art {
    /// A picture `width` screen pixels wide, as soon as it is read.
    pub fn picture(
        &mut self,
        file: &Path,
        svg: bool,
        width: u32,
        blurred: bool,
        cx: &mut Context<Self>,
    ) -> (Option<Arc<RenderImage>>, State) {
        self.now += 1;
        let key = PictureKey {
            file: file.to_owned(),
            width: width.max(1),
            blurred,
        };
        if let Some(kept) = self.pictures.get_mut(&key) {
            kept.used = self.now;
            return (kept.image.clone(), kept.state);
        }
        // Until then, the same one in another size.
        let other = |(k, v): (&PictureKey, &Kept)| {
            (k.file == key.file && k.blurred == blurred).then(|| v.image.clone())?
        };
        let other = self.pictures.iter().find_map(other);
        let kept = Kept {
            image: None,
            state: State::Loading,
            used: self.now,
        };
        self.pictures.insert(key.clone(), kept);
        cx.spawn(async move |this, cx| {
            let of = key.clone();
            let work = cx
                .background_executor()
                .spawn(async move { read(&of, svg) });
            let image = work.await;
            let _ = this.update(cx, |art, cx| {
                if let Some(kept) = art.pictures.get_mut(&key) {
                    kept.state = match image {
                        Some(_) => State::Ready,
                        None => State::Broken,
                    };
                    kept.image = image.map(|i| Arc::new(RenderImage::new(vec![Frame::new(i)])));
                    cx.notify();
                }
            });
        })
        .detach();
        (other, State::Loading)
    }

    /// `size` in screen pixels, colours as `0xRRGGBB`. None: show the source.
    pub fn formula(
        &mut self,
        tex: &str,
        display: bool,
        size: f32,
        color: u32,
        accent: u32,
    ) -> Option<Formula> {
        self.now += 1;
        let key = FormulaKey {
            tex: tex.to_owned(),
            display,
            size: (size * 10.0).round() as u32,
            color,
            accent,
        };
        let now = self.now;
        let (formula, used) = self.formulas.entry(key).or_insert_with(|| {
            let made = formula::draw(tex, display, size, color, accent, fonts());
            let made = made.and_then(|f| {
                Some(Formula {
                    width: f.image.width as f32,
                    height: f.image.height as f32,
                    baseline: f.baseline,
                    image: Arc::new(RenderImage::new(vec![Frame::new(drawn(f.image)?)])),
                })
            });
            (made, now)
        });
        *used = now;
        formula.clone()
    }

    /// Lets go of what wasn't shown for long. Before drawing, as pictures
    /// must not leave the graphics card while a frame uses them.
    pub fn trim(&mut self, window: &mut Window, cx: &mut App) {
        let mut gone = vec![];
        if self.pictures.len() > PICTURES {
            let mut used: Vec<u64> = self.pictures.values().map(|k| k.used).collect();
            used.sort_unstable();
            let oldest = used[used.len() - PICTURES * 3 / 4];
            self.pictures.retain(|_, k| {
                let keep = k.used >= oldest || k.state == State::Loading;
                if !keep {
                    gone.extend(k.image.take());
                }
                keep
            });
        }
        if self.formulas.len() > FORMULAS {
            let mut used: Vec<u64> = self.formulas.values().map(|k| k.1).collect();
            used.sort_unstable();
            let oldest = used[used.len() - FORMULAS * 3 / 4];
            self.formulas.retain(|_, (f, used)| {
                let keep = *used >= oldest;
                if !keep {
                    gone.extend(f.take().map(|f| f.image));
                }
                keep
            });
        }
        for image in gone {
            cx.drop_image(image, Some(window));
        }
    }
}
