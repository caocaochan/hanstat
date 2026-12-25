//! The page of "Read on the web", inside the main window: WebView2 on Windows,
//! WebKit on macOS and WebKitGTK on Linux (docs/comics-plan.md §7).

use image::RgbaImage;
use std::cell::RefCell;
use std::rc::Rc;

#[cfg(target_os = "linux")]
#[path = "web_view/linux.rs"]
mod page;
#[cfg(target_os = "macos")]
#[path = "web_view/mac.rs"]
mod page;
#[cfg(windows)]
#[path = "web_view/windows.rs"]
mod page;

pub use page::{WebPage, clear_closed, main_window};

pub enum Event {
    /// From the script in the page; not to be trusted.
    Message(String),
    /// This page begins to load.
    Leaving(String),
    /// The address, as the browser knows it.
    Here {
        url: String,
        back: bool,
        forward: bool,
    },
    Title(String),
    /// Loaded, or why not.
    Loaded(Result<(), String>),
    NewWindow(String),
    /// A link to something that is no website.
    Blocked,
    /// The page wanted to save a file, which is not done.
    Download,
    /// One of the [`Taken`]; on Linux the app has every key first.
    #[cfg(not(target_os = "linux"))]
    Key(gpui::Keystroke),
    Crashed,
    /// There is a new picture of the page to paint.
    #[cfg(target_os = "linux")]
    Drawn,
    /// Text was copied on the page.
    #[cfg(target_os = "linux")]
    Copied(String),
}

/// What a page is for.
pub enum Role {
    /// With a script for the sites 夜读 knows.
    Shown(String),
    /// The same, never on the screen.
    Hidden(String),
}

/// Key combinations 夜读 takes from the page, as `format_keystroke` writes
/// them, in lower case.
pub type Taken = Rc<RefCell<Vec<String>>>;

/// The visible page, as the browser gives it.
pub enum Photo {
    #[cfg(windows)]
    Jpeg(Vec<u8>),
    #[cfg(target_os = "macos")]
    Tiff(Vec<u8>),
    #[cfg(target_os = "linux")]
    Drawn(std::sync::Arc<hanstat::web_page::nest::Picture>),
}

impl Photo {
    /// Takes some time: not for the main thread.
    pub fn decode(&self) -> Result<RgbaImage, String> {
        match self {
            #[cfg(windows)]
            Photo::Jpeg(bytes) => hanstat_comics::picture::decode(bytes),
            #[cfg(target_os = "macos")]
            Photo::Tiff(bytes) => {
                let jpeg = page::jpeg(bytes).ok_or("the page could not be pictured")?;
                hanstat_comics::picture::decode(&jpeg)
            }
            #[cfg(target_os = "linux")]
            Photo::Drawn(drawn) => {
                let mut pixels = drawn.pixels.clone();
                for p in pixels.as_chunks_mut::<4>().0 {
                    p.swap(0, 2);
                    p[3] = 255;
                }
                RgbaImage::from_raw(drawn.width, drawn.height, pixels)
                    .ok_or_else(|| "the page could not be pictured".to_owned())
            }
        }
    }
}
