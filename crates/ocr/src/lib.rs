//! Text recognition for comics (`docs/comics-plan.md` §5).
//!
//! Two engines give the same [`Line`]s: PP-OCRv6 ([`pp`]) everywhere, and
//! Chrome Screen AI ([`screen_ai`]) on desktops. The desktop app runs them in
//! a helper process ([`worker`]), so a crash in third-party code costs one
//! page and not the app; Android calls [`pp`] directly.

#[cfg(target_os = "android")]
pub mod cores;
pub mod pp;
#[cfg(not(target_os = "android"))]
pub mod screen_ai;
mod tiles;
#[cfg(not(target_os = "android"))]
pub mod worker;

pub use hanstat_comics::text::{CharBox, Line, Rect};
use hanstat_reading_core::lang::Lang;
use serde::{Deserialize, Serialize};

/// A picture, 8-bit RGB without padding.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Page {
    pub fn new(width: u32, height: u32, rgb: Vec<u8>) -> Result<Self, String> {
        let want = u64::from(width) * u64::from(height) * 3;
        if width == 0 || height == 0 || rgb.len() as u64 != want {
            return Err(format!(
                "a {width}×{height} picture needs {want} bytes, got {}",
                rgb.len()
            ));
        }
        Ok(Self { width, height, rgb })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Engine {
    PpOcr,
    ScreenAi,
}

impl Engine {
    /// Engine and version of its model for `lang`: part of the key recognised
    /// text is kept under, so changing a model must change it.
    pub const fn id(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::PpOcr, Lang::Ja) => "ppocr-v6-manga-0.3-1",
            (Self::PpOcr, _) => "ppocr-v6-small-1",
            (Self::ScreenAi, _) => "screen-ai-153.07-1",
        }
    }

    pub fn from_arg(arg: &str) -> Option<Self> {
        match arg {
            "pp-ocr" => Some(Self::PpOcr),
            "screen-ai" => Some(Self::ScreenAi),
            _ => None,
        }
    }

    pub const fn arg(self) -> &'static str {
        match self {
            Self::PpOcr => "pp-ocr",
            Self::ScreenAi => "screen-ai",
        }
    }
}

/// Reads one tile of a page.
trait Reader {
    fn read_tile(&mut self, page: &Page, lang: Lang) -> Result<Vec<Line>, String>;
}
