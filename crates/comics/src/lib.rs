//! What the desktop app and Android share about comics (`docs/comics-plan.md`).
//!
//! - [`book`] opens a comic file or folder and reads its pages, [`picture`]
//!   decodes them, [`info`] and [`mokuro`] read what others wrote about them.
//! - [`library`] turns a file into an entry of the [`store`]; [`shelf`] keeps
//!   the entries with their covers and copies, and [`cards`] says how both apps
//!   show them.
//! - `hanstat-ocr` turns a page into [`text::Line`]s, [`panels`] finds its
//!   panels, and [`bubbles`] turns both into text to look words up in.
//!   [`reading`] keeps all that and adds the user's corrections.
//! - [`pages`] lays pages out on the screen.

pub mod book;
pub mod bubbles;
pub mod cards;
mod epub;
pub mod info;
pub mod library;
pub mod mokuro;
pub mod order;
pub mod pages;
pub mod panels;
pub mod picture;
pub mod reading;
pub mod shelf;
pub mod store;
pub mod text;
