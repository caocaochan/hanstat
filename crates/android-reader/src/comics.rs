//! Text recognition for comics on Android: PP-OCRv6 in the app's own
//! process. ONNX Runtime comes in the APK (`fetchOnnxRuntime` in
//! `android/app/build.gradle.kts`), the models are downloaded on request.

use crate::{ReaderError, korean};
use hanstat_comics::bubbles::{Direction, at, korean_space, korean_space_always};
use hanstat_comics::panels::panels;
use hanstat_comics::reading::{PageBubble, Wanted, language, page_text};
use hanstat_comics::text::{Line, Rect};
use hanstat_media::models;
use hanstat_ocr::{Engine, Page, pp};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::script::TABLES;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// A model file, to be saved as `folder/name` in the app's model folder.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicModelFile {
    pub folder: String,
    pub name: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

/// What reading comics in `language` (a code such as `ja`) needs; in every
/// language without one.
#[uniffi::export]
pub fn comic_model_files(language: Option<String>) -> Vec<ComicModelFile> {
    let models: &[&models::Model] = match language.as_deref() {
        None => &[
            &models::PP_OCR,
            &models::PP_OCR_KOREAN,
            &models::PP_OCR_MANGA,
        ],
        Some("ko") => &[&models::PP_OCR, &models::PP_OCR_KOREAN],
        Some("ja") => &[&models::PP_OCR_MANGA],
        Some(_) => &[&models::PP_OCR],
    };
    models
        .iter()
        .flat_map(|m| m.files.iter().map(|f| (m.id, f)))
        .map(|(folder, f)| ComicModelFile {
            folder: folder.to_owned(),
            name: f.name.to_owned(),
            url: f.url.to_owned(),
            sha256: f.sha256.to_owned(),
            size: f.size,
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ComicRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl From<Rect> for ComicRect {
    fn from(r: Rect) -> Self {
        Self {
            x0: r.x0,
            y0: r.y0,
            x1: r.x1,
            y1: r.y1,
        }
    }
}

impl From<ComicRect> for Rect {
    fn from(r: ComicRect) -> Self {
        Self::new(r.x0, r.y0, r.x1, r.y1)
    }
}

/// The text of one bubble, in reading order on its page.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicBubble {
    pub text: String,
    pub rect: ComicRect,
    pub vertical: bool,
    /// What a correction is saved under.
    pub key: String,
    pub corrected: bool,
}

/// A character of a bubble. Offsets are UTF-16, as in Kotlin.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ComicSpot {
    pub bubble: u32,
    pub offset: u32,
}

/// The text of a page and where it is, in picture pixels.
#[derive(uniffi::Object)]
pub struct ComicText(Vec<(PageBubble, Utf16)>);

impl ComicText {
    pub(crate) fn new(bubbles: Vec<PageBubble>) -> Arc<Self> {
        let with_units = |b: PageBubble| {
            let units = Utf16::new(&b.bubble.text);
            (b, units)
        };
        Arc::new(Self(bubbles.into_iter().map(with_units).collect()))
    }

    /// The UTF-16 offset of a byte.
    pub(crate) fn offset(&self, bubble: usize, byte: usize) -> u32 {
        self.0.get(bubble).map_or(0, |b| b.1.at(byte as u32))
    }
}

#[uniffi::export]
impl ComicText {
    pub fn bubbles(&self) -> Vec<ComicBubble> {
        let record = |(b, _): &(PageBubble, Utf16)| ComicBubble {
            text: b.bubble.text.clone(),
            rect: b.bubble.rect.into(),
            vertical: b.bubble.vertical,
            key: b.key.clone(),
            corrected: b.corrected,
        };
        self.0.iter().map(record).collect()
    }

    /// The character at a point of the page; `reach` more pixels around the
    /// text count as well, for a finger.
    pub fn at(&self, x: f32, y: f32, reach: f32) -> Option<ComicSpot> {
        let bubbles = self.0.iter().map(|(b, _)| &b.bubble);
        let (i, byte) = at(bubbles, x, y, reach)?;
        Some(ComicSpot {
            bubble: i as u32,
            offset: self.0[i].1.at(byte as u32),
        })
    }

    /// Where a part of a bubble's text is.
    pub fn rects(&self, bubble: u32, start: u32, end: u32) -> Vec<ComicRect> {
        let Some((b, units)) = self.0.get(bubble as usize) else {
            return Vec::new();
        };
        let found = b.bubble.rects(units.byte(start)..units.byte(end));
        found.into_iter().map(ComicRect::from).collect()
    }
}

/// The language of a comic nobody has told us, as a tag such as `zh-Hant`.
/// `None` while there is too little text.
#[uniffi::export]
pub fn comic_language(texts: Vec<String>) -> Option<String> {
    let lang = language(texts.iter().map(String::as_str))?;
    if !lang.is_zh() {
        return Some(lang.tag().to_owned());
    }
    let chars = || texts.iter().flat_map(|t| t.chars());
    let traditional = chars().filter(|c| TABLES.trad_only.contains(c)).count();
    let simplified = chars().filter(|c| TABLES.simp_only.contains(c)).count();
    Some(
        if traditional > simplified {
            "zh-Hant"
        } else {
            "zh-Hans"
        }
        .to_owned(),
    )
}

#[derive(uniffi::Object)]
pub struct ComicReader(Mutex<pp::PpOcr>);

#[uniffi::export]
impl ComicReader {
    /// `folder` holds the folders of [`comic_model_files`]. Dropping the
    /// reader frees its memory.
    #[uniffi::constructor]
    pub fn new(folder: String) -> Result<Arc<Self>, ReaderError> {
        let folder = Path::new(&folder);
        let files = pp::Files {
            runtime: "libonnxruntime.so".into(),
            models: folder.join(models::PP_OCR.id),
            korean: folder.join(models::PP_OCR_KOREAN.id),
            japanese: folder.join(models::PP_OCR_MANGA.id),
        };
        pp::PpOcr::new(files, true, 4)
            .map(|e| Arc::new(Self(Mutex::new(e))))
            .map_err(open)
    }

    /// Read a picture that is no comic's page, about a second (blocking; call
    /// off the main thread). `rgba` is a `Bitmap.Config.ARGB_8888` bitmap's
    /// buffer, `language` a code such as `ja`.
    pub fn read_picture(
        &self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        language: String,
        right_to_left: bool,
    ) -> Result<Arc<ComicText>, ReaderError> {
        let lang = lang(&language)?;
        let direction = direction(right_to_left);
        let page = Page::new(width, height, rgb(&rgba)).map_err(open)?;
        drop(rgba);
        let wanted = Wanted {
            hash: "",
            size: (width, height),
            engine: Engine::PpOcr.id(lang),
            lang,
            direction,
            given: None,
            korean_space: &*korean_spacing(lang),
            corrections: &[],
        };
        page_text(
            None,
            &wanted,
            &mut || Ok(panels(width, height, &page.rgb, direction)),
            &mut || self.lines(&page, lang),
        )
        .map(ComicText::new)
        .map_err(open)
    }
}

impl ComicReader {
    pub(crate) fn lines(&self, page: &Page, lang: Lang) -> Result<Vec<Line>, String> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .read(page, lang)
    }
}

pub(crate) fn lang(code: &str) -> Result<Lang, ReaderError> {
    Lang::from_code(code).ok_or_else(|| open(format!("no language {code:?}")))
}

pub(crate) fn direction(right_to_left: bool) -> Direction {
    if right_to_left {
        Direction::RightToLeft
    } else {
        Direction::LeftToRight
    }
}

type Spacing = Box<dyn Fn(&str, &str) -> bool>;

/// Whether a line break in Korean stands for a space.
pub(crate) fn korean_spacing(lang: Lang) -> Spacing {
    let kiwi = korean::morphology()
        .filter(|_| lang.is_ko())
        .map(|m| korean::analyzer(m, &[]));
    Box::new(move |before: &str, after: &str| {
        kiwi.as_ref()
            .and_then(|analyze| analyze(&[format!("{before} {after}")]).ok()?.pop())
            .map_or_else(
                || korean_space_always(before, after),
                |found| {
                    let morphemes = found.iter().map(|m| (m.bytes.clone(), m.tag.as_str()));
                    korean_space(before.len() + 1, morphemes)
                },
            )
    })
}

fn open(detail: String) -> ReaderError {
    ReaderError::Open { detail }
}

/// Without the alpha channel; a page is opaque.
pub(crate) fn rgb(rgba: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    for pixel in rgba.as_chunks::<4>().0 {
        rgb.extend_from_slice(&pixel[..3]);
    }
    rgb
}

/// UTF-16 offsets for the byte offsets of a text, and back.
struct Utf16(Vec<(u32, u32)>);

impl Utf16 {
    fn new(text: &str) -> Self {
        let mut units = 0;
        let mut at = Vec::with_capacity(text.len() / 3 + 1);
        for (byte, c) in text.char_indices() {
            at.push((byte as u32, units));
            units += c.len_utf16() as u32;
        }
        at.push((text.len() as u32, units));
        Self(at)
    }

    fn at(&self, byte: u32) -> u32 {
        let i = self.0.partition_point(|&(b, _)| b < byte);
        self.0.get(i).or(self.0.last()).map_or(0, |&(_, u)| u)
    }

    fn byte(&self, unit: u32) -> usize {
        let i = self.0.partition_point(|&(_, u)| u < unit);
        self.0
            .get(i)
            .or(self.0.last())
            .map_or(0, |&(b, _)| b as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_are_utf16_and_pixels_lose_their_alpha() {
        let units = Utf16::new("我𠮷a한");
        assert_eq!([0, 3, 7, 8, 11].map(|b| units.at(b)), [0, 1, 3, 4, 5]);
        assert_eq!(
            [0, 1, 3, 4, 5, 9].map(|u| units.byte(u)),
            [0, 3, 7, 8, 11, 11]
        );
        assert_eq!(rgb(&[1, 2, 3, 255, 4, 5, 6, 255]), [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn languages_have_kotlins_tags() {
        let tag = |text: &str| comic_language(vec![text.to_owned()]);
        assert_eq!(
            tag("今天天气真好啊我们一起去公园吧").as_deref(),
            Some("zh-Hans")
        );
        assert_eq!(
            tag("今天天氣真好啊我們一起去公園吧").as_deref(),
            Some("zh-Hant")
        );
        assert_eq!(tag("今日はいい天気ですねと言った").as_deref(), Some("ja"));
        assert_eq!(tag("好"), None);
    }

    #[test]
    fn each_language_has_its_models_and_names_are_what_the_engine_opens() {
        let names = |language: Option<&str>| -> Vec<String> {
            comic_model_files(language.map(str::to_owned))
                .iter()
                .map(|f| format!("{}/{}", f.folder, f.name))
                .collect()
        };
        for name in [pp::DETECTOR, pp::RECOGNISER, pp::DICTIONARY] {
            assert!(names(Some("zh")).contains(&format!("{}/{name}", models::PP_OCR.id)));
        }
        assert_eq!(names(Some("zh")).len(), 3);
        for name in [pp::RECOGNISER, pp::DICTIONARY] {
            assert!(names(Some("ko")).contains(&format!("{}/{name}", models::PP_OCR_KOREAN.id)));
        }
        for name in [pp::DETECTOR, pp::RECOGNISER, pp::CHARACTERS] {
            assert!(names(Some("ja")).contains(&format!("{}/{name}", models::PP_OCR_MANGA.id)));
        }
        assert_eq!(names(Some("ja")).len(), 3);
        assert_eq!(names(None).len(), 8);
    }
}
