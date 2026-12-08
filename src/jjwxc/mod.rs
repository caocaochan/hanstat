//! JJWXC (晋江文学城) novels as Library books, as in the Android app: sign
//! in, enter a book's ID or link, tick chapters (VIP ones the account
//! bought too), and get an EPUB that grows as chapters are added later.
//! Windows and macOS only: sign-in and VIP chapters need a WebView, and the
//! Flatpak's runtime has none.
//!
//! - [`client`]: the book page, free chapters, the sign-in check (HTTP).
//! - [`font`]: undoing VIP chapters' obfuscation font.
//! - [`epub`]: the book.
//! - [`store`]: chapters fetched, and each novel's book.
//! - [`web`]: the WebView helper process.
//! - [`worker`]: sign-in and downloads, off the UI thread.
//! - [`ui`]: the window.

#[cfg(any(windows, target_os = "macos"))]
mod client;
#[cfg(any(windows, target_os = "macos"))]
mod epub;
#[cfg(any(windows, target_os = "macos"))]
mod font;
#[cfg(any(windows, target_os = "macos"))]
mod store;
#[cfg(any(windows, target_os = "macos"))]
mod ui;
#[cfg(any(windows, target_os = "macos"))]
mod web;
#[cfg(any(windows, target_os = "macos"))]
mod worker;

#[cfg(any(windows, target_os = "macos"))]
pub use ui::JjState;
#[cfg(any(windows, target_os = "macos"))]
pub use web::{ARG, run_helper};

/// Whether this build can download from JJWXC.
pub const AVAILABLE: bool = cfg!(any(windows, target_os = "macos"));

/// The window's id (its layer, for closing the front window).
pub const WINDOW_ID: &str = "jjwxc-books";

#[cfg(not(any(windows, target_os = "macos")))]
mod none {
    use crate::App;
    use eframe::egui;

    #[derive(Default)]
    pub struct JjState {
        pub open: bool,
    }

    impl App {
        pub(crate) fn jj_open(&mut self, _: &egui::Context) {}
        pub(crate) fn jj_close(&mut self, _: &egui::Context) {
            self.jj.open = false;
        }
        pub(crate) fn jj_tick(&mut self, _: &egui::Context) {}
        pub(crate) fn jj_window(&mut self, _: &egui::Context) {}
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub use none::JjState;
