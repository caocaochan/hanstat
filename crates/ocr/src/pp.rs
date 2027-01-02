//! PP-OCRv6 small, its manga version for Japanese, and PP-OCRv5's Korean
//! recogniser (v6 has no Hangul).

use crate::{CharBox, Line, Page, Reader, Rect, tiles};
use hanstat_reading_core::lang::Lang;
use image::RgbImage;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Longest side the detector sees. 1600 finds small lettering that 960
/// misses, for 1.7 times the CPU time. A phone takes 1280: the same accuracy
/// on real pages, and a sixth faster (docs/comics-plan.md, C1).
const DETECTION_SIDE: u32 = if cfg!(target_os = "android") {
    1280
} else {
    1600
};

/// What the manga detector's author recommends. It finds small lettering at
/// this size, and vertical text ended early less often than at 1600.
const MANGA_SIDE: u32 = 960;

/// Where the downloaded files are.
#[derive(Clone, Debug)]
pub struct Files {
    /// `onnxruntime.dll`, `libonnxruntime.so` or `.dylib`; on Android the
    /// name alone finds the copy in the APK.
    pub runtime: PathBuf,
    /// [`DETECTOR`], [`RECOGNISER`] and [`DICTIONARY`].
    pub models: PathBuf,
    /// [`RECOGNISER`] and [`DICTIONARY`] for Korean.
    pub korean: PathBuf,
    /// [`DETECTOR`], [`RECOGNISER`] and [`CHARACTERS`] for Japanese.
    pub japanese: PathBuf,
}

pub const DETECTOR: &str = "det.onnx";
pub const RECOGNISER: &str = "rec.onnx";
pub const DICTIONARY: &str = "rec.yml";
/// What a recogniser that comes without a [`DICTIONARY`] has instead: its
/// characters, one in a line.
pub const CHARACTERS: &str = "rec.txt";

/// Which of [`Files`]' models read a language.
#[derive(Clone, Copy, PartialEq)]
enum Set {
    Most,
    Korean,
    Japanese,
}

impl Set {
    fn of(lang: Lang) -> Self {
        match lang {
            Lang::Ko => Self::Korean,
            Lang::Ja => Self::Japanese,
            _ => Self::Most,
        }
    }

    fn options(self) -> ppocr::OcrOptions {
        let usual = ppocr::OcrOptions::default();
        match self {
            // As its author recommends.
            Self::Japanese => ppocr::OcrOptions {
                detection_threshold: 0.15,
                box_threshold: 0.25,
                ..usual
            },
            _ => usual,
        }
    }
}

pub struct PpOcr {
    files: Files,
    cpu_only: bool,
    threads: usize,
    /// Active session for one [`Set`]; switching language sets drops the
    /// previous session before constructing the new one so models do not overlap.
    session: Option<(Set, ppocr::PpOcr)>,
}

impl PpOcr {
    /// `threads` is for the CPU; Android uses its fast cores instead. `cpu_only` leaves the graphics card alone.
    pub fn new(files: Files, cpu_only: bool, threads: usize) -> Result<Self, String> {
        load_runtime(&files.runtime)?;
        Ok(Self {
            files,
            cpu_only,
            threads: threads.max(1),
            session: None,
        })
    }

    /// Load the models for `lang` ahead of the first page. Says what runs them.
    pub fn prepare(&mut self, lang: Lang) -> Result<String, String> {
        let session = self.session(lang)?;
        Ok(format!("{:?}", session.backend_info().selected))
    }

    pub fn read(&mut self, page: &Page, lang: Lang) -> Result<Vec<Line>, String> {
        tiles::read(self, page, lang)
    }

    fn session(&mut self, lang: Lang) -> Result<&mut ppocr::PpOcr, String> {
        // The runtime starts its threads with the first session, and they stay
        // on the cores this one is on.
        #[cfg(target_os = "android")]
        let _pinned = crate::cores::Pinned::to_fast();
        let set = Set::of(lang);
        if self
            .session
            .as_ref()
            .is_none_or(|(loaded, _)| *loaded != set)
        {
            // Drop the previous language set's ONNX sessions before building the
            // replacement so det.onnx/rec.onnx heaps do not coexist.
            self.session = None;
            let files = &self.files;
            let (detector, recogniser) = match set {
                Set::Most => (&files.models, &files.models),
                Set::Korean => (&files.models, &files.korean),
                Set::Japanese => (&files.japanese, &files.japanese),
            };
            let paths = ppocr::ModelPaths {
                detection: detector.join(DETECTOR),
                recognition: recogniser.join(RECOGNISER),
                dictionary: dictionary(recogniser)?,
            };
            let config = ppocr::Config {
                backend: if self.cpu_only {
                    ppocr::Backend::Cpu
                } else {
                    ppocr::Backend::Auto
                },
                intra_threads: Some(self.threads),
                detection_max_side: if set == Set::Japanese {
                    MANGA_SIDE
                } else {
                    DETECTION_SIDE
                },
                ..Default::default()
            };
            let created = ppocr::PpOcr::with_config(paths, config).map_err(|e| e.to_string())?;
            self.session = Some((set, created));
        }
        self.session
            .as_mut()
            .map(|(_, s)| s)
            .ok_or_else(|| "no session".to_owned())
    }
}

impl Reader for PpOcr {
    fn read_tile(&mut self, page: &Page, lang: Lang) -> Result<Vec<Line>, String> {
        let image = RgbImage::from_raw(page.width, page.height, page.rgb.clone())
            .ok_or("the picture's size does not match its data")?;
        #[cfg(target_os = "android")]
        let _pinned = crate::cores::Pinned::to_fast();
        let session = self.session(lang)?;
        let options = Set::of(lang).options();
        let finish = |mut lines: Vec<ppocr::TextLine>| -> Vec<Line> {
            if lang.is_ja() {
                ppocr::japanese::fix_lines(&mut lines);
            }
            lines.into_iter().map(convert).collect()
        };
        let mut lines = finish(session.ocr(&image, options).map_err(|e| e.to_string())?);

        // The detector often starts a line after a thin 一 or ends it before
        // a ー. Read such lines again with that end included.
        let wider: Vec<(usize, Rect)> = (0..lines.len())
            .filter_map(|i| Some((i, with_lost_ends(page, &lines, i)?)))
            .collect();
        if wider.is_empty() {
            return Ok(lines);
        }
        let crops: Vec<RgbImage> = wider
            .iter()
            .map(|(_, r)| {
                let (x, y) = (r.x0 as u32, r.y0 as u32);
                image::imageops::crop_imm(&image, x, y, r.width() as u32, r.height() as u32)
                    .to_image()
            })
            .collect();
        let Ok(again) = session.recognize(&crops, options) else {
            return Ok(lines);
        };
        for ((i, rect), mut new) in wider.into_iter().zip(finish(again)) {
            let old = &mut lines[i];
            let same = new.text.contains(old.text.as_str()) && new.text.len() > old.text.len();
            if same && new.vertical == old.vertical && new.score >= options.recognition_threshold {
                new.shift(rect.x0, rect.y0);
                *old = new;
            }
        }
        Ok(lines)
    }
}

/// The [`DICTIONARY`] in `folder`, first made from [`CHARACTERS`] if there is
/// none.
fn dictionary(folder: &Path) -> Result<PathBuf, String> {
    let path = folder.join(DICTIONARY);
    if path.is_file() {
        return Ok(path);
    }
    let from = folder.join(CHARACTERS);
    let list = std::fs::read_to_string(&from).map_err(|e| format!("{}: {e}", from.display()))?;
    let mut yaml = String::from("character_dict:\n");
    for c in list.lines() {
        yaml.push_str("  - '");
        yaml.push_str(if c == "'" { "''" } else { c });
        yaml.push_str("'\n");
    }
    // Another process may be doing the same.
    let part = folder.join(format!("{DICTIONARY}.{}", std::process::id()));
    let saved = std::fs::write(&part, yaml).and_then(|()| std::fs::rename(&part, &path));
    match saved {
        Ok(()) => Ok(path),
        Err(_) if path.is_file() => Ok(path),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Line `i`'s rectangle with the character the detector left out at either
/// end: a small mark on its own just past it, touching neither the band's
/// sides (a balloon's outline) nor another line. `None` when there is none.
fn with_lost_ends(page: &Page, lines: &[Line], i: usize) -> Option<Rect> {
    let line = &lines[i];
    let at = |x: u32, y: u32| {
        let p = (y as usize * page.width as usize + x as usize) * 3;
        let [r, g, b] = [page.rgb[p], page.rgb[p + 1], page.rgb[p + 2]].map(u32::from);
        (r * 3 + g * 6 + b) / 10
    };
    let pixels = |r: Rect| {
        let (x1, y1) = (
            (r.x1 as u32).min(page.width),
            (r.y1 as u32).min(page.height),
        );
        (r.y0 as u32..y1).flat_map(move |y| (r.x0 as u32..x1).map(move |x| (x, y)))
    };
    // Ink is the rarer of dark and light inside the line.
    let (mut low, mut high) = (255, 0);
    for (x, y) in pixels(line.rect) {
        low = low.min(at(x, y));
        high = high.max(at(x, y));
    }
    if high < low + 80 {
        return None;
    }
    let middle = (low + high) / 2;
    let dark = pixels(line.rect)
        .filter(|&(x, y)| at(x, y) < middle)
        .count();
    let dark_ink = dark * 2 < pixels(line.rect).count();

    let thick = line.size();
    let reach = thick * 1.2;
    let mut wide = line.rect;
    for start in [true, false] {
        let r = line.rect;
        let end = match (line.vertical, start) {
            (false, true) => Rect::new((r.x0 - reach).max(0.0), r.y0, r.x0, r.y1),
            (false, false) => Rect::new(r.x1, r.y0, (r.x1 + reach).min(page.width as f32), r.y1),
            (true, true) => Rect::new(r.x0, (r.y0 - reach).max(0.0), r.x1, r.y0),
            (true, false) => Rect::new(r.x0, r.y1, r.x1, (r.y1 + reach).min(page.height as f32)),
        };
        let taken = |o: &Line| o.rect.overlap_x(&end) > 0.0 && o.rect.overlap_y(&end) > 0.0;
        if lines.iter().enumerate().any(|(j, o)| j != i && taken(o)) {
            continue;
        }
        let mut ink = 0;
        let mut mark: Option<Rect> = None;
        for (x, y) in pixels(end).filter(|&(x, y)| (at(x, y) < middle) == dark_ink) {
            ink += 1;
            let (x, y) = (x as f32, y as f32);
            let dot = Rect::new(x, y, x + 1.0, y + 1.0);
            mark = Some(mark.map_or(dot, |m| m.union(&dot)));
        }
        let Some(mark) = mark else { continue };
        let clear = 2.0;
        let sides = if line.vertical {
            mark.x0 >= end.x0 + clear && mark.x1 <= end.x1 - clear
        } else {
            mark.y0 >= end.y0 + clear && mark.y1 <= end.y1 - clear
        };
        let far = match (line.vertical, start) {
            (false, true) => mark.x0 >= end.x0 + clear,
            (false, false) => mark.x1 <= end.x1 - clear,
            (true, true) => mark.y0 >= end.y0 + clear,
            (true, false) => mark.y1 <= end.y1 - clear,
        };
        if sides && far && ink as f32 >= thick * thick * 0.01 {
            wide = wide.union(&end);
        }
    }
    (wide != line.rect).then_some(wide)
}

fn convert(line: ppocr::TextLine) -> Line {
    let rect =
        |b: ppocr::BoundingBox| Rect::new(b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32);
    let mut text = String::with_capacity(line.text.len());
    let mut chars = Vec::with_capacity(line.characters.len());
    let mut score = 0.0;
    for c in &line.characters {
        let start = text.len() as u32;
        text.push(c.character);
        score += c.confidence;
        if !c.character.is_whitespace() {
            chars.push(CharBox {
                start,
                end: text.len() as u32,
                rect: rect(c.bbox),
            });
        }
    }
    Line {
        rect: rect(line.bbox),
        vertical: line.is_vertical,
        score: score / line.characters.len().max(1) as f32,
        text,
        chars,
    }
}

/// ONNX Runtime is loaded once in a process.
fn load_runtime(library: &Path) -> Result<(), String> {
    static LOADED: OnceLock<Result<(), String>> = OnceLock::new();
    LOADED
        .get_or_init(|| {
            #[cfg(windows)]
            preload_directml(library);
            // `ort` panics instead of failing when the library is missing or
            // is another version.
            let name = library.to_string_lossy().into_owned();
            std::panic::catch_unwind(|| {
                let runtime = ort::init_from(name).with_telemetry(false);
                #[cfg(target_os = "android")]
                let runtime = runtime
                    .with_global_thread_pool(phone_threads()?)
                    // Without its arena the runtime keeps 90 MB between pages
                    // instead of 620, for a tenth more time.
                    .with_execution_providers([
                        ort::execution_providers::CPUExecutionProvider::default()
                            .with_arena_allocator(false)
                            .build(),
                    ]);
                runtime.commit()
            })
            .map_err(|p| {
                let why = p
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| p.downcast_ref::<&str>().copied())
                    .unwrap_or("unknown error");
                format!("ONNX Runtime could not be loaded: {why}")
            })?
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
        .clone()
}

/// One pool on the fast cores, whose threads wait awake for a moment between
/// two steps. Asleep, they come back on slow cores: a page took 3.6 s instead
/// of 1.4 s on a Pixel 8 Pro. `ppocr` turns that waiting off for a session's
/// own threads, and a shared pool replaces those.
#[cfg(target_os = "android")]
fn phone_threads() -> ort::Result<ort::environment::GlobalThreadPoolOptions> {
    ort::environment::GlobalThreadPoolOptions::default()
        .with_intra_threads(crate::cores::fast().len().clamp(1, 8))?
        .with_inter_threads(1)?
        .with_spin_control(true)
}

/// `onnxruntime.dll` asks for `DirectML.dll` by name, and Windows would hand
/// it the older copy in System32. A library already loaded under that name
/// wins, so load ours first. Without it, the CPU still works.
#[cfg(windows)]
fn preload_directml(runtime: &Path) {
    let ours = runtime.with_file_name("DirectML.dll");
    if let Ok(library) = unsafe { libloading::Library::new(&ours) } {
        std::mem::forget(library);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white page with black marks, and lines found on it.
    fn page(marks: &[[u32; 4]]) -> Page {
        let mut page = Page::new(300, 100, vec![255; 300 * 100 * 3]).unwrap();
        for &[x0, y0, x1, y1] in marks {
            for y in y0..y1 {
                let row = (y * 300) as usize * 3;
                page.rgb[row + x0 as usize * 3..row + x1 as usize * 3].fill(0);
            }
        }
        page
    }

    fn line(x0: f32, x1: f32) -> Line {
        Line {
            text: "緒".into(),
            rect: Rect::new(x0, 30.0, x1, 70.0),
            vertical: false,
            score: 0.9,
            chars: Vec::new(),
        }
    }

    #[test]
    fn a_thin_first_or_last_character_is_taken_back() {
        let glyph = [110, 40, 130, 60];
        let lines = [line(100.0, 200.0)];
        let ends = |marks: &[[u32; 4]]| with_lost_ends(&page(marks), &lines, 0);
        assert_eq!(ends(&[glyph]), None);
        let before = ends(&[glyph, [65, 49, 98, 52]]).unwrap();
        assert_eq!((before.x0, before.x1), (52.0, 200.0));
        let after = ends(&[glyph, [205, 49, 235, 52]]).unwrap();
        assert_eq!((after.x0, after.x1), (100.0, 248.0));
        // A balloon's outline crosses the band; a panel's edge fills it.
        assert_eq!(ends(&[glyph, [80, 0, 83, 100]]), None);
        assert_eq!(ends(&[glyph, [0, 40, 60, 60]]), None);
    }

    #[test]
    fn a_list_of_characters_becomes_a_dictionary() {
        let folder = std::env::temp_dir().join(format!("yedu-characters-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(dictionary(&folder).is_err());
        std::fs::write(folder.join(CHARACTERS), "!\n'\n一\n").unwrap();
        let path = dictionary(&folder).unwrap();
        let yaml = std::fs::read_to_string(&path).unwrap();
        assert_eq!(yaml, "character_dict:\n  - '!'\n  - ''''\n  - '一'\n");
        // One that is there is left alone.
        std::fs::write(&path, "x").unwrap();
        assert_eq!(dictionary(&folder).unwrap(), path);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn another_line_there_keeps_its_characters() {
        let marks = [[110, 40, 130, 60], [65, 49, 98, 52]];
        let lines = [line(100.0, 200.0), line(20.0, 99.0)];
        assert_eq!(with_lost_ends(&page(&marks), &lines, 0), None);
    }
}
