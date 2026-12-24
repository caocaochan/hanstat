//! No page can be inside the main window here, so none is ever made.

use super::{Event, Role, Taken};
use async_channel::{Receiver, Sender};
use gpui::{Bounds, Pixels};
use std::path::PathBuf;

pub enum WebPage {}

#[rustfmt::skip]
impl WebPage {
    pub fn new(_: isize, _: PathBuf, _: Taken, _: Role, _: Sender<Event>) -> Result<Self, String> {
        Err("Pages open in a window of their own here.".to_owned())
    }
    pub fn load(&self, _: &str) { match *self {} }
    pub fn reload(&self) { match *self {} }
    pub fn stop(&self) { match *self {} }
    pub fn back(&self) { match *self {} }
    pub fn forward(&self) { match *self {} }
    pub fn run(&self, _: &str) { match *self {} }
    pub fn scrolled(&self) -> Receiver<f64> { match *self {} }
    pub fn show(&self, _: bool) { match *self {} }
    pub fn enable(&self, _: bool) { match *self {} }
    pub fn focus(&self) { match *self {} }
    pub fn press(&self, _: &str) { match *self {} }
    pub fn leave(&self) { match *self {} }
    pub fn moved(&self) { match *self {} }
    pub fn place(&self, _: Bounds<Pixels>, _: f32, _: &[(Bounds<Pixels>, f32)]) { match *self {} }
    pub fn capture(&self) -> Receiver<Result<Vec<u8>, String>> { match *self {} }
    pub fn clear_site(&self, _: &[&str]) { match *self {} }
    pub fn park(&self, _: f32) { match *self {} }
    pub fn clear_all(&self) { match *self {} }
}

pub fn main_window(_: &gpui::Window) -> Option<isize> {
    None
}
