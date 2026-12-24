//! The page of "Read on the web": inside the main window on Windows, in a
//! window of its own elsewhere (docs/comics-plan.md §7).

use gpui::Keystroke;
use std::cell::RefCell;
use std::rc::Rc;

#[cfg(windows)]
#[path = "web_view/windows.rs"]
mod page;
#[cfg(not(windows))]
#[path = "web_view/none.rs"]
mod page;

pub use page::{WebPage, main_window};

/// Whether pages open inside the main window.
pub const INSIDE: bool = cfg!(windows);

#[cfg_attr(not(windows), allow(dead_code))]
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
    Key(Keystroke),
    Crashed,
}

/// What a page is for.
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Role {
    /// With a script for the sites 夜读 knows.
    Shown(String),
    /// The same, never on the screen.
    Hidden(String),
}

/// Key combinations 夜读 takes from the page, as `format_keystroke` writes
/// them, in lower case.
pub type Taken = Rc<RefCell<Vec<String>>>;
