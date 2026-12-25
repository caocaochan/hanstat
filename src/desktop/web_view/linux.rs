//! A website inside the main window, on Linux (docs/comics-plan.md §7.6).
//!
//! The browser is a process of its own that draws to a display of ours
//! (`hanstat::web_page`). Here its pictures are painted where the page is, and
//! the pointer, the keyboard and the clipboard are handed on to it.

use super::{Event, Photo, Role, Taken};
use async_channel::{Receiver, Sender};
use gpui::{
    App, AppContext, Bounds, Context, CursorStyle, DispatchPhase, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Hitbox, KeyDownEvent, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderImage, ScrollDelta, ScrollWheelEvent,
    UTF16Selection, Window, point, px, size,
};
use hanstat::web_page::nest::{Held, News, Order, Picture, Shape, locked};
use hanstat::web_page::{Browser, Cmd, Said, Told};
use hanstat_comics::web;
use image::{Frame, RgbaImage};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};

type Senders = Arc<Mutex<HashMap<u32, Sender<Event>>>>;

/// The browser's process with all pages; it ends with the last of them.
struct Running {
    browser: Browser,
    senders: Senders,
    next: Cell<u32>,
}

thread_local! {
    static RUNNING: RefCell<Weak<Running>> = RefCell::default();
}

fn told(senders: &Senders, what: Told) {
    let to = |page: u32, event: Event| {
        if let Some(out) = locked(senders).get(&page) {
            let _ = out.try_send(event);
        }
    };
    let all = |event: fn() -> Event| {
        for out in locked(senders).values() {
            let _ = out.try_send(event());
        }
    };
    match what {
        Told::News(News::Drawn(page)) => to(page, Event::Drawn),
        Told::News(News::Copied(page, text)) => to(page, Event::Copied(text)),
        Told::Gone => all(|| Event::Crashed),
        Told::Said(said) => {
            if let Said::Failed { why } = &said {
                for out in locked(senders).values() {
                    let _ = out.try_send(Event::Loaded(Err(why.clone())));
                }
            }
            let Some(page) = said.page() else { return };
            let event = match said {
                Said::Message { json, .. } => Event::Message(json),
                Said::Leaving { url, .. } => Event::Leaving(url),
                Said::Here {
                    url, back, forward, ..
                } => Event::Here { url, back, forward },
                Said::Title { title, .. } => Event::Title(title),
                Said::Loaded { why, .. } => Event::Loaded(why.map_or(Ok(()), Err)),
                Said::NewWindow { url, .. } => Event::NewWindow(url),
                Said::Blocked { .. } => Event::Blocked,
                Said::Download { .. } => Event::Download,
                Said::Crashed { .. } => Event::Crashed,
                Said::Answer { .. } | Said::Failed { .. } => return,
            };
            to(page, event);
        }
    }
}

fn running(profile: &Path) -> Result<Rc<Running>, String> {
    let there = RUNNING.with(|r| r.borrow().upgrade());
    if let Some(there) = there.filter(|r| r.browser.is_alive()) {
        return Ok(there);
    }
    let senders = Senders::default();
    let out = Arc::clone(&senders);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let browser = Browser::start(&exe, profile, move |what| told(&out, what))?;
    let made = Rc::new(Running {
        browser,
        senders,
        next: Cell::new(1),
    });
    RUNNING.with(|r| *r.borrow_mut() = Rc::downgrade(&made));
    Ok(made)
}

/// A picture of the page as GPUI has it.
struct Painted {
    number: u64,
    image: Arc<RenderImage>,
}

pub struct WebPage(Rc<Page>);

struct Page {
    running: Rc<Running>,
    page: u32,
    room: Cell<(i32, i32, f32)>,
    shown: Cell<bool>,
    enabled: Cell<bool>,
    focused: Cell<bool>,
    painted: RefCell<Vec<Painted>>,
    /// Pictures the graphics card may still be drawing, with an age.
    old: RefCell<Vec<(u8, Arc<RenderImage>)>>,
    pressed: Cell<u32>,
    typing: RefCell<Option<Entity<Typing>>>,
}

impl Drop for Page {
    fn drop(&mut self) {
        locked(&self.running.senders).remove(&self.page);
        self.order(Order::Closed(self.page));
        self.running.browser.tell(&Cmd::Close { page: self.page });
    }
}

impl Page {
    fn order(&self, order: Order) {
        self.running.browser.order(order);
    }

    fn point(&self, at: Point<Pixels>, area: Bounds<Pixels>) {
        let at = at - area.origin;
        self.order(Order::Pointer {
            page: self.page,
            x: at.x.into(),
            y: at.y.into(),
        });
    }

    /// The pictures to paint, new ones uploaded.
    fn images(&self, window: &mut Window) -> Vec<(Bounds<f32>, Arc<RenderImage>)> {
        // The last frame may still be drawn from the ones before.
        self.old.borrow_mut().retain_mut(|(age, image)| {
            *age += 1;
            if *age > 2 {
                let _ = window.drop_image(Arc::clone(image));
            }
            *age <= 2
        });
        let shown = self.running.browser.shown(self.page);
        let mut painted = self.painted.borrow_mut();
        let mut fresh = false;
        let before = std::mem::take(&mut *painted);
        let mut out = Vec::new();
        for layer in &shown.layers {
            let number = layer.picture.number;
            let known = before.iter().find(|p| p.number == number);
            let image = match known {
                Some(p) => Arc::clone(&p.image),
                None => {
                    fresh = true;
                    let Some(image) = gpu(&layer.picture) else {
                        continue;
                    };
                    image
                }
            };
            painted.push(Painted {
                number,
                image: Arc::clone(&image),
            });
            let place = Bounds::new(point(layer.x, layer.y), size(layer.width, layer.height));
            out.push((place, image));
        }
        let gone = before
            .into_iter()
            .filter(|p| !painted.iter().any(|n| n.number == p.number));
        self.old.borrow_mut().extend(gone.map(|p| (0, p.image)));
        if fresh {
            self.order(Order::Painted(self.page));
        }
        out
    }
}

fn gpu(picture: &Picture) -> Option<Arc<RenderImage>> {
    // GPUI wants blue first as well.
    let image = RgbaImage::from_raw(picture.width, picture.height, picture.pixels.clone())?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(image)])))
}

impl WebPage {
    pub fn new(
        _: isize,
        profile: PathBuf,
        _: Taken,
        role: Role,
        out: Sender<Event>,
    ) -> Result<Self, String> {
        let running = running(&profile)?;
        let page = running.next.get();
        running.next.set(page + 1);
        locked(&running.senders).insert(page, out);
        let made = Self(Rc::new(Page {
            running,
            page,
            room: Cell::new((0, 0, 0.0)),
            shown: Cell::new(true),
            enabled: Cell::new(true),
            focused: Cell::new(false),
            painted: RefCell::default(),
            old: RefCell::default(),
            pressed: Cell::new(0),
            typing: RefCell::default(),
        }));
        made.park(1.0);
        made.tell(Cmd::New {
            page,
            script: match role {
                Role::Shown(script) => format!("{}\n{script}", web::SCRIPT),
                Role::Hidden(script) => script,
            },
        });
        Ok(made)
    }

    fn tell(&self, cmd: Cmd) {
        self.0.running.browser.tell(&cmd);
    }

    fn room(&self, width: i32, height: i32, scale: f32) {
        let page = self.0.page;
        if self.0.room.replace((width, height, scale)) != (width, height, scale) {
            self.0.order(Order::Room {
                page,
                width,
                height,
                scale,
            });
        }
    }

    /// Out of sight, but drawing: a hidden page stops its timers.
    pub fn park(&self, screen: f32) {
        let (w, h, _) = self.0.room.get();
        let (w, h) = if w > 1 { (w, h) } else { (1280, 853) };
        self.room(w, h, screen);
        self.show(true);
    }

    pub fn load(&self, url: &str) {
        self.tell(Cmd::Load {
            page: self.0.page,
            url: url.to_owned(),
        });
    }

    pub fn reload(&self) {
        self.tell(Cmd::Reload { page: self.0.page });
    }

    pub fn stop(&self) {
        self.tell(Cmd::Stop { page: self.0.page });
    }

    pub fn back(&self) {
        self.tell(Cmd::Back { page: self.0.page });
    }

    pub fn forward(&self) {
        self.tell(Cmd::Forward { page: self.0.page });
    }

    pub fn run(&self, script: &str) {
        self.tell(Cmd::Run {
            page: self.0.page,
            script: script.to_owned(),
        });
    }

    /// How far the page is scrolled down.
    pub fn scrolled(&self) -> Receiver<f64> {
        let (send, answer) = async_channel::bounded(1);
        let browser = &self.0.running.browser;
        browser.ask(self.0.page, "window.scrollY", move |y| {
            let _ = send.try_send(y.parse().unwrap_or(0.0));
        });
        answer
    }

    pub fn show(&self, on: bool) {
        if self.0.shown.replace(on) != on {
            self.0.order(Order::Sleep(self.0.page, !on));
        }
    }

    /// Whether clicks go to the page at all: not while a menu is open.
    pub fn enable(&self, on: bool) {
        self.0.enabled.set(on);
    }

    pub fn focus(&self) {
        self.0.focused.set(true);
        self.0.order(Order::Focus(Some(self.0.page)));
    }

    /// Presses a key in the page, by its DOM name.
    pub fn press(&self, key: &str) {
        let key = match key {
            " " => "space".to_owned(),
            key => key.trim_start_matches("Arrow").to_ascii_lowercase(),
        };
        if let Some(code) = named(&key) {
            self.0.order(Order::Press {
                page: self.0.page,
                code,
                held: Held::default(),
            });
        }
    }

    /// Gives the keyboard back to 夜读.
    pub fn leave(&self) {
        self.0.focused.set(false);
        self.0.order(Order::Focus(None));
    }

    pub fn moved(&self) {}

    /// Where the page is. What lies above it is painted after it.
    pub fn place(&self, area: Bounds<Pixels>, screen: f32, _: &[(Bounds<Pixels>, f32)]) {
        let round = |v: Pixels| f32::from(v).round() as i32;
        let (w, h) = (round(area.size.width), round(area.size.height));
        if w > 1 && h > 1 {
            self.room(w, h, screen);
        }
    }

    /// The visible page, once all it did so far is drawn.
    pub fn capture(&self) -> Receiver<Result<Photo, String>> {
        let (send, answer) = async_channel::bounded(1);
        let browser = &self.0.running.browser;
        browser.picture(self.0.page, move |picture| {
            let picture = picture.ok_or_else(|| "the page shows nothing".to_owned());
            let _ = send.try_send(picture.map(Photo::Drawn));
        });
        answer
    }

    /// Deletes everything a site keeps here, cookies of its whole domain included.
    pub fn clear_site(&self, origins: &[&str]) {
        let hosts = origins.iter().filter_map(|o| web::host(o));
        self.tell(Cmd::ClearSites {
            hosts: hosts.map(str::to_owned).collect(),
        });
    }

    pub fn clear_all(&self) {
        self.tell(Cmd::ClearAll);
    }

    /// Hands a key to the page. `false`: it is text, which comes through
    /// [`Typing`], if anything there takes text.
    pub fn take_key(&self, ev: &KeyDownEvent, cx: &mut App) -> bool {
        let Some((code, held)) = key_code(ev) else {
            return false;
        };
        let v = ev.keystroke.key.as_str();
        if held.control && v == "v" || held.shift && v == "insert" {
            // The page sees the clipboard only when something is pasted.
            let text = cx.read_from_clipboard().and_then(|c| c.text());
            self.0.order(Order::Clipboard(text.unwrap_or_default()));
        }
        self.0.order(Order::Press {
            page: self.0.page,
            code,
            held,
        });
        true
    }

    /// Paints the page and listens to the mouse over it.
    pub fn paint(
        &self,
        area: Bounds<Pixels>,
        hitbox: &Hitbox,
        keyboard: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        let page = &self.0;
        for (place, image) in page.images(window) {
            let place = place.map(px);
            let place = Bounds::new(place.origin + area.origin, place.size);
            let _ = window.paint_image(place, Default::default(), image, 0, false);
        }
        let shown = page.running.browser.shown(page.page);
        if page.enabled.get() {
            window.set_cursor_style(cursor(shown.cursor), hitbox);
        }
        if let Some(at) = shown.typing.filter(|_| page.focused.get()) {
            let mut typing = page.typing.borrow_mut();
            let typing = typing.get_or_insert_with(|| {
                let page = Rc::downgrade(page);
                cx.new(|_| Typing {
                    page,
                    composed: String::new(),
                    at: Bounds::default(),
                })
            });
            let [x, y, w, h] = at.map(|v| px(v as f32));
            typing.update(cx, |t, _| t.at = Bounds::new(point(x, y), size(w, h)));
            let handler = ElementInputHandler::new(area, typing.clone());
            window.handle_input(keyboard, handler, cx);
        }
        self.listen(area, hitbox, window);
    }

    fn listen(&self, area: Bounds<Pixels>, hitbox: &Hitbox, window: &mut Window) {
        let (page, over) = (Rc::clone(&self.0), hitbox.clone());
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, _| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let on = page.enabled.get() && over.is_hovered(window);
            if on || page.pressed.get() > 0 {
                page.order(Order::Held(held_keys(&ev.modifiers)));
                page.point(ev.position, area);
            } else {
                page.order(Order::Left);
            }
        });
        let (page, over) = (Rc::clone(&self.0), hitbox.clone());
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, _| {
            let on = page.enabled.get() && over.is_hovered(window);
            if phase != DispatchPhase::Bubble || !on {
                return;
            }
            page.pressed.set(page.pressed.get() + 1);
            page.order(Order::Held(held_keys(&ev.modifiers)));
            page.point(ev.position, area);
            page.order(Order::Button {
                code: button(ev.button),
                down: true,
            });
        });
        let page = Rc::clone(&self.0);
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, _| {
            if phase != DispatchPhase::Bubble || page.pressed.get() == 0 {
                return;
            }
            page.pressed.set(page.pressed.get() - 1);
            page.point(ev.position, area);
            page.order(Order::Button {
                code: button(ev.button),
                down: false,
            });
        });
        let (page, over) = (Rc::clone(&self.0), hitbox.clone());
        window.on_mouse_event(move |ev: &ScrollWheelEvent, phase, window, _| {
            let on = page.enabled.get() && over.is_hovered(window);
            if phase != DispatchPhase::Bubble || !on {
                return;
            }
            page.point(ev.position, area);
            page.order(match ev.delta {
                ScrollDelta::Pixels(by) => Order::Wheel {
                    x: -f32::from(by.x),
                    y: -f32::from(by.y),
                    steps: None,
                },
                ScrollDelta::Lines(by) => {
                    // GPUI makes three lines of a step; fifteen is what
                    // compositors make of one.
                    let (x, y) = (-by.x / 3.0, -by.y / 3.0);
                    Order::Wheel {
                        x: x * 15.0,
                        y: y * 15.0,
                        steps: Some((x, y)),
                    }
                }
            });
        });
    }
}

/// Everything websites left here, while no page is open.
pub fn clear_closed(profile: &Path) {
    // The browser may still run, for the page out of sight.
    match RUNNING.with(|r| r.borrow().upgrade()) {
        Some(running) => running.browser.tell(&Cmd::ClearAll),
        None => drop(std::fs::remove_dir_all(profile)),
    }
}

/// The app draws the page itself: there is no window to know.
pub fn main_window(_: &Window) -> Option<isize> {
    Some(0)
}

// ----- text of input methods

/// Takes what an input method writes, for the page.
struct Typing {
    page: Weak<Page>,
    composed: String,
    /// The text cursor on the page.
    at: Bounds<Pixels>,
}

impl Typing {
    fn order(&self, order: Order) {
        if let Some(page) = self.page.upgrade() {
            page.order(order);
        }
    }
}

fn byte_of(text: &str, utf16: usize) -> usize {
    let mut seen = 0;
    for (i, c) in text.char_indices() {
        if seen >= utf16 {
            return i;
        }
        seen += c.len_utf16();
    }
    text.len()
}

impl EntityInputHandler for Typing {
    // What is on the page stays there.
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.composed.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let end = self.composed.encode_utf16().count();
        (end > 0).then_some(0..end)
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if !std::mem::take(&mut self.composed).is_empty() {
            self.order(Order::Composing(String::new(), None));
        }
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.composed.clear();
        self.order(Order::Typed(text.to_owned()));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.composed = text.to_owned();
        let selected = selected.map(|r| (byte_of(text, r.start), byte_of(text, r.end)));
        self.order(Order::Composing(text.to_owned(), selected));
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        element: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(self.at.origin + element.origin, self.at.size))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

// ----- names

fn held_keys(m: &Modifiers) -> Held {
    Held {
        shift: m.shift,
        control: m.control,
        alt: m.alt,
        logo: m.platform,
    }
}

/// Buttons as Linux counts them.
fn button(which: MouseButton) -> u32 {
    match which {
        MouseButton::Left => 0x110,
        MouseButton::Right => 0x111,
        MouseButton::Middle => 0x112,
        MouseButton::Navigate(gpui::NavigationDirection::Back) => 0x113,
        MouseButton::Navigate(gpui::NavigationDirection::Forward) => 0x114,
    }
}

fn cursor(shape: Option<Shape>) -> CursorStyle {
    let Some(shape) = shape else {
        return CursorStyle::None;
    };
    match shape {
        Shape::Pointer => CursorStyle::PointingHand,
        Shape::Text => CursorStyle::IBeam,
        Shape::VerticalText => CursorStyle::IBeamCursorForVerticalLayout,
        Shape::Crosshair | Shape::Cell => CursorStyle::Crosshair,
        Shape::Grab | Shape::AllScroll | Shape::Move => CursorStyle::OpenHand,
        Shape::Grabbing => CursorStyle::ClosedHand,
        Shape::NotAllowed | Shape::NoDrop => CursorStyle::OperationNotAllowed,
        Shape::EResize => CursorStyle::ResizeRight,
        Shape::WResize => CursorStyle::ResizeLeft,
        Shape::NResize => CursorStyle::ResizeUp,
        Shape::SResize => CursorStyle::ResizeDown,
        Shape::EwResize => CursorStyle::ResizeLeftRight,
        Shape::NsResize => CursorStyle::ResizeUpDown,
        Shape::NwResize | Shape::SeResize | Shape::NwseResize => CursorStyle::ResizeUpLeftDownRight,
        Shape::NeResize | Shape::SwResize | Shape::NeswResize => CursorStyle::ResizeUpRightDownLeft,
        Shape::ColResize => CursorStyle::ResizeColumn,
        Shape::RowResize => CursorStyle::ResizeRow,
        _ => CursorStyle::Arrow,
    }
}

/// Codes of Linux (`input-event-codes.h`) for GPUI's names of keys.
fn named(key: &str) -> Option<u32> {
    Some(match key {
        "escape" => 1,
        "backspace" => 14,
        "tab" => 15,
        "enter" => 28,
        "space" => 57,
        "f11" => 87,
        "f12" => 88,
        "home" => 102,
        "up" => 103,
        "pageup" => 104,
        "left" => 105,
        "right" => 106,
        "end" => 107,
        "down" => 108,
        "pagedown" => 109,
        "insert" => 110,
        "delete" => 111,
        _ => {
            let n: u32 = key.strip_prefix('f')?.parse().ok()?;
            (1..=10).contains(&n).then_some(58 + n)?
        }
    })
}

/// The key of an American keyboard that types this, and whether with Shift.
fn typing(c: char) -> Option<(u32, bool)> {
    const ROWS: [(u32, &str, &str); 4] = [
        (2, "1234567890-=", "!@#$%^&*()_+"),
        (16, "qwertyuiop[]", "QWERTYUIOP{}"),
        (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
        (43, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
    ];
    if c == ' ' {
        return Some((57, false));
    }
    ROWS.iter().find_map(|(first, plain, shifted)| {
        let at = |row: &str| row.chars().position(|x| x == c).map(|n| first + n as u32);
        at(plain)
            .map(|code| (code, false))
            .or_else(|| at(shifted).map(|code| (code, true)))
    })
}

fn key_code(ev: &KeyDownEvent) -> Option<(u32, Held)> {
    let stroke = &ev.keystroke;
    let mut held = held_keys(&stroke.modifiers);
    if let Some(code) = named(&stroke.key) {
        return Some((code, held));
    }
    let one = |text: &str| {
        let mut chars = text.chars();
        chars.next().filter(|_| chars.next().is_none())
    };
    if held.control || held.alt || held.logo {
        let (code, shift) = typing(one(&stroke.key)?)?;
        held.shift |= shift;
        return Some((code, held));
    }
    let (code, shift) = typing(one(stroke.key_char.as_deref()?)?)?;
    held.shift = shift;
    Some((code, held))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(key: &str, typed: Option<&str>, control: bool) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: gpui::Keystroke {
                modifiers: Modifiers {
                    control,
                    ..Default::default()
                },
                key: key.into(),
                key_char: typed.map(str::to_owned),
            },
            is_held: false,
        }
    }

    #[test]
    fn keys_have_the_codes_of_linux() {
        let code = |ev: &KeyDownEvent| key_code(ev).map(|(code, held)| (code, held.shift));
        assert_eq!(code(&pressed("a", Some("a"), false)), Some((30, false)));
        assert_eq!(code(&pressed("a", Some("A"), false)), Some((30, true)));
        assert_eq!(code(&pressed("?", Some("?"), false)), Some((53, true)));
        assert_eq!(code(&pressed("m", Some("m"), false)), Some((50, false)));
        assert_eq!(code(&pressed("c", None, true)), Some((46, false)));
        assert_eq!(code(&pressed("left", None, false)), Some((105, false)));
        assert_eq!(code(&pressed("f5", None, false)), Some((63, false)));
        // Not on this keyboard: it arrives as text.
        assert_eq!(code(&pressed("é", Some("é"), false)), None);
    }

    #[test]
    fn selections_of_input_methods_are_counted_in_utf16() {
        assert_eq!(byte_of("中文", 1), 3);
        assert_eq!(byte_of("😀a", 2), 4);
        assert_eq!(byte_of("中文", 9), 6);
    }
}
