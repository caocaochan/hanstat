//! A Wayland compositor with one client: the process that shows websites
//! ([`super::gtk`]). What the client draws becomes pictures that 夜读 paints in
//! its own window, and 夜读 hands on the pointer and the keyboard. So a website
//! is inside the window on Wayland, where no program may put another's window
//! into its own, and on X11 alike.
//!
//! It runs on a thread of its own. Pictures come through shared memory, which
//! needs nothing of the graphics driver. The client is told that it is seen
//! ([`Order::Painted`]) when its picture was painted, so it never draws faster
//! than 夜读 does.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use wayland_protocols::wp::cursor_shape::v1::server::{
    wp_cursor_shape_device_v1::{self as shape_device, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::{self as shape_manager, WpCursorShapeManagerV1},
};
use wayland_protocols::wp::fractional_scale::v1::server::{
    wp_fractional_scale_manager_v1::{self as scale_manager, WpFractionalScaleManagerV1},
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::text_input::zv3::server::{
    zwp_text_input_manager_v3::{self as input_manager, ZwpTextInputManagerV3},
    zwp_text_input_v3::{self as text_input, ZwpTextInputV3},
};
use wayland_protocols::wp::viewporter::server::{
    wp_viewport::{self, WpViewport},
    wp_viewporter::{self, WpViewporter},
};
use wayland_protocols::xdg::shell::server::{
    xdg_popup::{self, XdgPopup},
    xdg_positioner::{self, XdgPositioner},
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};
use wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use wayland_server::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::{self, WlCallback},
    wl_compositor::{self, WlCompositor},
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::{self, WlDataDeviceManager},
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
    wl_keyboard::{self, WlKeyboard},
    wl_output::{self, WlOutput},
    wl_pointer::{self, WlPointer},
    wl_region::{self, WlRegion},
    wl_seat::{self, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::{self, WlShmPool},
    wl_surface::{self, WlSurface},
};
use wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};

/// The title of a page's window, by which it is known here.
pub const TITLE: &str = "yedu-page-";
/// A page nobody paints still gets this many pictures a second, or it would
/// stop: one that loads out of sight, and one in a minimised window.
const UNSEEN: Duration = Duration::from_millis(50);
/// Fingers that say nothing for so long have left the touchpad, and the page
/// glides on. GPUI doesn't tell.
const LIFTED: Duration = Duration::from_millis(70);
/// Larger than any screen; a wrong size must not take all memory.
const LARGEST: i32 = 16_384;
/// More than anybody copies from a comic.
const LONGEST_COPY: u64 = 4 << 20;
const TEXT: &str = "text/plain;charset=utf-8";

pub type Shape = shape_device::Shape;

/// What a surface shows: blue, green, red, alpha.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// Another number for every picture.
    pub number: u64,
}

/// A picture and its place on the page, in pixels of the layout.
#[derive(Clone)]
pub struct Layer {
    pub picture: Arc<Picture>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// What is to be painted for a page.
#[derive(Clone, Default)]
pub struct Shown {
    /// The page, then its menus.
    pub layers: Vec<Layer>,
    /// `None` hides the pointer.
    pub cursor: Option<Shape>,
    /// Where the text cursor is, while the page takes text.
    pub typing: Option<[i32; 4]>,
}

pub enum Order {
    /// The room for a page, and how many pixels of the screen one of the
    /// layout has.
    Room {
        page: u32,
        width: i32,
        height: i32,
        scale: f32,
    },
    Closed(u32),
    /// Nobody will look at this page for a while: it draws nothing.
    Sleep(u32, bool),
    /// The last picture of this page was painted.
    Painted(u32),
    /// Answers once all that the client has sent so far is done.
    Now(u32, Box<dyn FnOnce(Option<Arc<Picture>>) + Send>),
    /// The page with the keyboard.
    Focus(Option<u32>),
    Pointer {
        page: u32,
        x: f32,
        y: f32,
    },
    /// The pointer went away.
    Left,
    Button {
        code: u32,
        down: bool,
    },
    Wheel {
        /// Down and right, in pixels of the layout.
        x: f32,
        y: f32,
        /// Steps of a wheel; without them it was a finger.
        steps: Option<(f32, f32)>,
    },
    Held(Held),
    /// A key goes down and up, on a page that need not have the keyboard.
    Press {
        page: u32,
        code: u32,
        held: Held,
    },
    Typed(String),
    /// Unfinished text of an input method, and its selection in bytes.
    Composing(String, Option<(usize, usize)>),
    /// What can be pasted next.
    Clipboard(String),
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Held {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub logo: bool,
}

/// What the client does by itself.
pub enum News {
    /// There is something new to paint.
    Drawn(u32),
    /// Text was copied on a page.
    Copied(u32, String),
}

pub fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

type Pages = Arc<Mutex<HashMap<u32, Shown>>>;

/// The compositor, as 夜读 holds it. It ends when this is dropped.
pub struct Nest {
    orders: Sender<Order>,
    wake: UnixStream,
    pages: Pages,
}

impl Nest {
    /// Also gives the end of the connection that is the client's.
    pub fn new(news: impl Fn(News) + Send + Sync + 'static) -> Result<(Self, OwnedFd), String> {
        let text = |e: std::io::Error| e.to_string();
        let display = Display::<State>::new().map_err(|e| e.to_string())?;
        let handle = display.handle();
        handle.create_global::<State, WlCompositor, ()>(6, ());
        handle.create_global::<State, WlShm, ()>(1, ());
        handle.create_global::<State, XdgWmBase, ()>(5, ());
        handle.create_global::<State, WlSeat, ()>(8, ());
        handle.create_global::<State, WlOutput, ()>(4, ());
        handle.create_global::<State, WlDataDeviceManager, ()>(3, ());
        handle.create_global::<State, WpViewporter, ()>(1, ());
        handle.create_global::<State, WpFractionalScaleManagerV1, ()>(1, ());
        handle.create_global::<State, WpCursorShapeManagerV1, ()>(1, ());
        handle.create_global::<State, ZwpTextInputManagerV3, ()>(1, ());
        let (ours, theirs) = UnixStream::pair().map_err(text)?;
        ours.set_nonblocking(true).map_err(text)?;
        let (wake, woken) = UnixStream::pair().map_err(text)?;
        wake.set_nonblocking(true).map_err(text)?;
        woken.set_nonblocking(true).map_err(text)?;
        let (orders, taken) = channel();
        let pages = Pages::default();
        let state = State {
            handle: handle.clone(),
            keymap: keymap()?,
            pages: Arc::clone(&pages),
            news: Arc::new(news),
            surfaces: HashMap::new(),
            rooms: HashMap::new(),
            next: 0,
            serial: 0,
            began: Instant::now(),
            pointers: Vec::new(),
            keyboards: Vec::new(),
            inputs: Vec::new(),
            devices: Vec::new(),
            under: None,
            at: (0.0, 0.0),
            pressed: 0,
            rolled: None,
            focus: None,
            typed_into: None,
            held: Held::default(),
            clipboard: Arc::from(""),
            copied_from: None,
        };
        handle
            .clone()
            .insert_client(ours, Arc::new(OneClient))
            .map_err(text)?;
        std::thread::Builder::new()
            .name("website display".into())
            .spawn(move || run(display, state, taken, woken))
            .map_err(text)?;
        let nest = Self {
            orders,
            wake,
            pages,
        };
        Ok((nest, theirs.into()))
    }

    pub fn order(&self, order: Order) {
        if self.orders.send(order).is_ok() {
            // A full pipe wakes it as well.
            let _ = (&self.wake).write(&[1]);
        }
    }

    pub fn shown(&self, page: u32) -> Shown {
        locked(&self.pages).get(&page).cloned().unwrap_or_default()
    }

    /// Sends orders from another thread.
    pub fn sender(&self) -> std::io::Result<impl Fn(Order) + Send + 'static> {
        let (orders, wake) = (self.orders.clone(), self.wake.try_clone()?);
        Ok(move |order| {
            if orders.send(order).is_ok() {
                let _ = (&wake).write(&[1]);
            }
        })
    }
}

struct OneClient;
impl ClientData for OneClient {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}

/// An American keyboard: what it can't type arrives as text.
fn keymap() -> Result<(File, u32), String> {
    let text = "xkb_keymap { xkb_keycodes { include \"evdev+aliases(qwerty)\" };
        xkb_types { include \"complete\" }; xkb_compatibility { include \"complete\" };
        xkb_symbols { include \"pc+us+inet(evdev)\" }; };";
    // SAFETY: a constant name; the descriptor is owned from here on.
    let fd = unsafe { libc::memfd_create(c"yedu-keymap".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(text.as_bytes())
        .and_then(|()| file.write_all(&[0]))
        .map_err(|e| e.to_string())?;
    Ok((file, text.len() as u32 + 1))
}

fn run(mut display: Display<State>, mut state: State, orders: Receiver<Order>, woken: UnixStream) {
    let mut drain = [0u8; 256];
    loop {
        let mut wait = [
            libc::pollfd {
                fd: display.backend().poll_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: woken.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: two valid entries.
        unsafe { libc::poll(wait.as_mut_ptr(), 2, state.patience()) };
        let _ = display.dispatch_clients(&mut state);
        if wait[1].revents != 0 {
            loop {
                match (&woken).read(&mut drain) {
                    // 夜读 let go of it.
                    Ok(0) => return,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
        while let Ok(order) = orders.try_recv() {
            if let Order::Now(page, answer) = order {
                let _ = display.dispatch_clients(&mut state);
                let shown = locked(&state.pages).get(&page).cloned();
                answer(shown.and_then(|s| s.layers.first().map(|l| Arc::clone(&l.picture))));
            } else {
                state.obey(order);
            }
        }
        state.go_on_unseen();
        state.end_roll();
        let _ = display.flush_clients();
    }
}

#[derive(Default)]
struct Pending {
    buffer: Option<Option<WlBuffer>>,
    waiting: Vec<WlCallback>,
    scale: Option<i32>,
    /// The size on the page, when the picture has another.
    size: Option<Option<(i32, i32)>>,
}

enum Role {
    None,
    Window {
        surface: XdgSurface,
        window: XdgToplevel,
        page: Option<u32>,
    },
    Menu {
        surface: XdgSurface,
        menu: XdgPopup,
        parent: u32,
        /// From the parent's corner.
        place: Place,
        takes_keys: bool,
    },
}

struct Surface {
    surface: WlSurface,
    pending: Pending,
    waiting: Vec<WlCallback>,
    since: Instant,
    picture: Option<Arc<Picture>>,
    scale: i32,
    size: Option<(i32, i32)>,
    /// The window without its shadow.
    geometry: (i32, i32, i32, i32),
    fraction: Option<WpFractionalScaleV1>,
    role: Role,
    configured: bool,
}

impl Surface {
    fn on_page(&self) -> (f32, f32) {
        match (self.size, &self.picture) {
            (Some((w, h)), _) => (w as f32, h as f32),
            (None, Some(p)) => {
                let by = self.scale.max(1) as f32;
                (p.width as f32 / by, p.height as f32 / by)
            }
            _ => (0.0, 0.0),
        }
    }
}

#[derive(Clone, Copy)]
struct Room {
    width: i32,
    height: i32,
    scale: f32,
    asleep: bool,
}

struct State {
    handle: DisplayHandle,
    keymap: (File, u32),
    pages: Pages,
    news: Arc<dyn Fn(News) + Send + Sync>,
    surfaces: HashMap<u32, Surface>,
    rooms: HashMap<u32, Room>,
    next: u32,
    serial: u32,
    began: Instant,
    pointers: Vec<WlPointer>,
    keyboards: Vec<WlKeyboard>,
    inputs: Vec<ZwpTextInputV3>,
    devices: Vec<WlDataDevice>,
    /// The surface under the pointer, and where on the page the pointer is.
    under: Option<u32>,
    at: (f32, f32),
    /// Buttons that are down: the pointer stays with its surface.
    pressed: u32,
    /// When fingers last scrolled.
    rolled: Option<Instant>,
    /// The page with the keyboard, and the surface that has it.
    focus: Option<u32>,
    typed_into: Option<u32>,
    held: Held,
    clipboard: Arc<str>,
    /// What was copied on a page last.
    copied_from: Option<WlDataSource>,
}

impl State {
    fn serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }

    fn now(&self) -> u32 {
        self.began.elapsed().as_millis() as u32
    }

    /// How long nothing may happen, for `poll`.
    fn patience(&self) -> i32 {
        let left = |of: Duration, since: Instant| of.saturating_sub(since.elapsed());
        let drawing = self
            .surfaces
            .iter()
            .filter(|(id, s)| !s.waiting.is_empty() && !self.sleeps(**id))
            .map(|(_, s)| left(UNSEEN, s.since));
        let lifted = self.rolled.map(|since| left(LIFTED, since));
        let next = drawing.chain(lifted).min();
        next.map_or(-1, |t| t.as_millis() as i32 + 1)
    }

    fn sleeps(&self, id: u32) -> bool {
        let room = self.page_of(id).and_then(|p| self.rooms.get(&p));
        room.is_some_and(|r| r.asleep)
    }

    fn end_roll(&mut self) {
        if self.rolled.is_none_or(|since| since.elapsed() < LIFTED) {
            return;
        }
        self.rolled = None;
        if self.under.is_none() {
            return;
        }
        let now = self.now();
        for p in &self.pointers {
            p.axis_source(wl_pointer::AxisSource::Finger);
            p.axis_stop(now, wl_pointer::Axis::VerticalScroll);
            p.axis_stop(now, wl_pointer::Axis::HorizontalScroll);
            p.frame();
        }
    }

    fn go_on(&mut self, which: impl Fn(&Self, u32, &Surface) -> bool) {
        let now = self.now();
        let ids: Vec<u32> = self
            .surfaces
            .iter()
            .filter(|(id, s)| !s.waiting.is_empty() && which(self, **id, s))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(s) = self.surfaces.get_mut(&id) {
                for callback in s.waiting.drain(..) {
                    callback.done(now);
                }
            }
        }
    }

    fn go_on_unseen(&mut self) {
        self.go_on(|state, id, s| s.since.elapsed() >= UNSEEN && !state.sleeps(id));
    }

    fn page_of(&self, id: u32) -> Option<u32> {
        let mut id = id;
        // A menu of a menu of a menu: more would be a mistake.
        for _ in 0..16 {
            match &self.surfaces.get(&id)?.role {
                Role::Window { page, .. } => return *page,
                Role::Menu { parent, .. } => id = *parent,
                Role::None => return None,
            }
        }
        None
    }

    /// Where the corner of a surface is on its page.
    fn corner(&self, id: u32) -> (f32, f32) {
        let (mut id, mut at) = (id, (0, 0));
        for _ in 0..16 {
            let Some(s) = self.surfaces.get(&id) else {
                break;
            };
            let (gx, gy, ..) = s.geometry;
            at = (at.0 - gx, at.1 - gy);
            let Role::Menu { parent, place, .. } = &s.role else {
                break;
            };
            // Both places are those of windows without their shadows.
            at = (at.0 + place.x, at.1 + place.y);
            if let Some(p) = self.surfaces.get(parent) {
                at = (at.0 + p.geometry.0, at.1 + p.geometry.1);
            }
            id = *parent;
        }
        (at.0 as f32, at.1 as f32)
    }

    /// The surfaces of a page from the bottom to the top.
    fn stack(&self, page: u32) -> Vec<u32> {
        let mut ids: Vec<u32> = self
            .surfaces
            .iter()
            .filter(|(id, s)| s.picture.is_some() && self.page_of(**id) == Some(page))
            .map(|(id, _)| *id)
            .collect();
        ids.sort_by_key(|id| {
            let window = self
                .surfaces
                .get(id)
                .is_some_and(|s| matches!(s.role, Role::Window { .. }));
            (!window, *id)
        });
        ids
    }

    /// Hands 夜读 what a page looks like now.
    fn show(&mut self, page: u32) {
        let layers = self
            .stack(page)
            .into_iter()
            .filter_map(|id| {
                let s = self.surfaces.get(&id)?;
                let ((x, y), (width, height)) = (self.corner(id), s.on_page());
                Some(Layer {
                    picture: s.picture.clone()?,
                    x,
                    y,
                    width,
                    height,
                })
            })
            .collect();
        if let Some(shown) = locked(&self.pages).get_mut(&page) {
            shown.layers = layers;
        }
        (self.news)(News::Drawn(page));
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Room {
                page,
                width,
                height,
                scale,
            } => {
                let room = Room {
                    asleep: self.rooms.get(&page).is_some_and(|r| r.asleep),
                    width: width.clamp(1, LARGEST),
                    height: height.clamp(1, LARGEST),
                    scale: scale.clamp(0.5, 8.0),
                };
                self.rooms.insert(page, room);
                locked(&self.pages).entry(page).or_default();
                for id in self.windows_of(page) {
                    self.fit(id);
                }
            }
            Order::Closed(page) => {
                self.rooms.remove(&page);
                locked(&self.pages).remove(&page);
                if self.focus == Some(page) {
                    self.focus = None;
                    self.place_keyboard();
                }
            }
            Order::Sleep(page, asleep) => {
                if let Some(room) = self.rooms.get_mut(&page) {
                    room.asleep = asleep;
                }
            }
            Order::Painted(page) => self.go_on(|state, id, _| state.page_of(id) == Some(page)),
            Order::Now(..) => {}
            Order::Focus(page) => {
                self.focus = page;
                self.place_keyboard();
            }
            Order::Pointer { page, x, y } => self.point(page, x, y),
            Order::Left => {
                if self.pressed == 0 {
                    self.leave_surface();
                }
            }
            Order::Button { code, down } => {
                if self.under.is_none() {
                    return;
                }
                let (serial, now) = (self.serial(), self.now());
                self.pressed = if down {
                    self.pressed + 1
                } else {
                    self.pressed.saturating_sub(1)
                };
                let state = if down {
                    wl_pointer::ButtonState::Pressed
                } else {
                    wl_pointer::ButtonState::Released
                };
                for p in &self.pointers {
                    p.button(serial, now, code, state);
                    p.frame();
                }
            }
            Order::Wheel { x, y, steps } => self.roll(x, y, steps),
            Order::Held(held) => self.hold(held),
            Order::Press { page, code, held } => {
                let focus = self.focus.replace(page);
                self.place_keyboard();
                let before = self.held;
                self.hold(held);
                let now = self.now();
                for state in [
                    wl_keyboard::KeyState::Pressed,
                    wl_keyboard::KeyState::Released,
                ] {
                    let serial = self.serial();
                    for k in &self.keyboards {
                        k.key(serial, now, code, state);
                    }
                }
                self.hold(before);
                self.focus = focus;
                self.place_keyboard();
            }
            Order::Typed(text) => self.each_input(|i| {
                i.preedit_string(None, 0, 0);
                i.commit_string(Some(text.clone()));
            }),
            Order::Composing(text, selected) => self.each_input(|i| {
                let end = text.len();
                let (a, b) = selected.unwrap_or((end, end));
                let shown = Some(text.clone()).filter(|t| !t.is_empty());
                i.preedit_string(shown, a.min(end) as i32, b.min(end) as i32);
            }),
            Order::Clipboard(text) => {
                self.clipboard = text.into();
                // The page would go on pasting what it copied itself.
                if let Some(source) = self.copied_from.take() {
                    source.cancelled();
                }
                self.offer();
            }
        }
    }

    fn windows_of(&self, page: u32) -> Vec<u32> {
        self.surfaces
            .iter()
            .filter(|(_, s)| matches!(&s.role, Role::Window { page: Some(p), .. } if *p == page))
            .map(|(id, _)| *id)
            .collect()
    }

    fn tell_scale(surface: &Surface, scale: f32) {
        if let Some(f) = &surface.fraction {
            f.preferred_scale((scale * 120.0).round() as u32);
        }
        if surface.surface.version() >= 6 {
            surface.surface.preferred_buffer_scale(scale.ceil() as i32);
        }
    }

    /// Tells a page's window how large it is.
    fn fit(&mut self, id: u32) {
        let serial = self.serial();
        let Some(s) = self.surfaces.get(&id) else {
            return;
        };
        let Role::Window {
            surface,
            window,
            page,
        } = &s.role
        else {
            return;
        };
        let room = page.and_then(|p| self.rooms.get(&p)).copied();
        let room = room.unwrap_or(Room {
            width: 1280,
            height: 900,
            scale: 1.0,
            asleep: false,
        });
        // Active always: a page nobody types into still blinks and animates.
        let states: Vec<u8> = [
            xdg_toplevel::State::Maximized,
            xdg_toplevel::State::Activated,
        ]
        .into_iter()
        .flat_map(|s| u32::from(s).to_ne_bytes())
        .collect();
        window.configure(room.width, room.height, states);
        surface.configure(serial);
        for (other, s) in &self.surfaces {
            if self.page_of(*other) == *page {
                Self::tell_scale(s, room.scale);
            }
        }
    }

    // ----- pointer

    fn point(&mut self, page: u32, x: f32, y: f32) {
        self.at = (x, y);
        let over = if self.pressed > 0 {
            self.under
        } else {
            let stack = self.stack(page);
            let top = stack.iter().rev().copied().find(|id| {
                let (cx, cy) = self.corner(*id);
                let (w, h) = self.surfaces.get(id).map_or((0.0, 0.0), Surface::on_page);
                x >= cx && y >= cy && x < cx + w && y < cy + h
            });
            top.or(stack.first().copied())
        };
        if over != self.under {
            self.leave_surface();
        }
        let Some(id) = over else { return };
        let Some(s) = self.surfaces.get(&id).map(|s| s.surface.clone()) else {
            return;
        };
        let (cx, cy) = self.corner(id);
        let (x, y) = (f64::from(x - cx), f64::from(y - cy));
        if self.under != Some(id) {
            self.under = Some(id);
            let serial = self.serial();
            for p in &self.pointers {
                p.enter(serial, &s, x, y);
                p.frame();
            }
            return;
        }
        let now = self.now();
        for p in &self.pointers {
            p.motion(now, x, y);
            p.frame();
        }
    }

    fn leave_surface(&mut self) {
        let Some(id) = self.under.take() else { return };
        self.pressed = 0;
        let serial = self.serial();
        if let Some(s) = self.surfaces.get(&id) {
            for p in &self.pointers {
                p.leave(serial, &s.surface);
                p.frame();
            }
        }
    }

    fn roll(&mut self, x: f32, y: f32, steps: Option<(f32, f32)>) {
        if self.under.is_none() {
            return;
        }
        self.rolled = steps.is_none().then(Instant::now);
        let now = self.now();
        for p in &self.pointers {
            p.axis_source(if steps.is_some() {
                wl_pointer::AxisSource::Wheel
            } else {
                wl_pointer::AxisSource::Finger
            });
            for (by, step, axis) in [
                (y, steps.map(|s| s.1), wl_pointer::Axis::VerticalScroll),
                (x, steps.map(|s| s.0), wl_pointer::Axis::HorizontalScroll),
            ] {
                if by == 0.0 {
                    continue;
                }
                if let Some(step) = step {
                    if p.version() >= 8 {
                        p.axis_value120(axis, (step * 120.0).round() as i32);
                    } else {
                        p.axis_discrete(axis, step.round() as i32);
                    }
                }
                p.axis(now, axis, f64::from(by));
            }
            p.frame();
        }
    }

    // ----- keyboard

    /// The keyboard belongs to the page, or to a menu that is open on it.
    fn place_keyboard(&mut self) {
        let wanted = self.focus.and_then(|page| {
            let stack = self.stack(page);
            let menu = stack.iter().rev().copied().find(|id| {
                let role = self.surfaces.get(id).map(|s| &s.role);
                matches!(
                    role,
                    Some(Role::Menu {
                        takes_keys: true,
                        ..
                    })
                )
            });
            menu.or_else(|| self.windows_of(page).first().copied())
        });
        if wanted == self.typed_into {
            return;
        }
        let serial = self.serial();
        if let Some(s) = self.typed_into.take().and_then(|id| self.surfaces.get(&id)) {
            for k in &self.keyboards {
                k.leave(serial, &s.surface);
            }
            for i in &self.inputs {
                i.leave(&s.surface);
            }
        }
        self.typed_into = wanted;
        if let Some(s) = wanted.and_then(|id| self.surfaces.get(&id)) {
            for k in &self.keyboards {
                k.enter(serial, &s.surface, Vec::new());
            }
            for i in &self.inputs {
                i.enter(&s.surface);
            }
        }
        self.tell_held();
    }

    fn hold(&mut self, held: Held) {
        if std::mem::replace(&mut self.held, held) != held {
            self.tell_held();
        }
    }

    fn tell_held(&mut self) {
        if self.typed_into.is_none() {
            return;
        }
        let serial = self.serial();
        // The real modifiers of X11, in the order of every keymap.
        let on = u32::from(self.held.shift)
            | u32::from(self.held.control) << 2
            | u32::from(self.held.alt) << 3
            | u32::from(self.held.logo) << 6;
        for k in &self.keyboards {
            k.modifiers(serial, on, 0, 0, 0);
        }
    }

    fn each_input(&mut self, tell: impl Fn(&ZwpTextInputV3)) {
        for i in &self.inputs {
            let Some(typing) = i.data::<Mutex<Typing>>() else {
                continue;
            };
            let typing = locked(typing);
            if typing.on {
                tell(i);
                i.done(typing.commits);
            }
        }
    }

    // ----- clipboard

    fn offer(&mut self) {
        for device in &self.devices {
            let Some(client) = device.client() else {
                continue;
            };
            if self.clipboard.is_empty() {
                device.selection(None);
                continue;
            }
            let version = device.version();
            let made = client.create_resource::<WlDataOffer, Arc<str>, State>(
                &self.handle,
                version,
                Arc::clone(&self.clipboard),
            );
            let Ok(offer) = made else { continue };
            device.data_offer(&offer);
            offer.offer(TEXT.into());
            offer.offer("UTF8_STRING".into());
            device.selection(Some(&offer));
        }
    }

    // ----- surfaces

    fn commit(&mut self, id: u32) {
        let first = {
            let Some(s) = self.surfaces.get_mut(&id) else {
                return;
            };
            let pending = std::mem::take(&mut s.pending);
            if s.waiting.is_empty() && !pending.waiting.is_empty() {
                s.since = Instant::now();
            }
            s.waiting.extend(pending.waiting);
            if let Some(scale) = pending.scale {
                s.scale = scale;
            }
            if let Some(size) = pending.size {
                s.size = size;
            }
            match pending.buffer {
                Some(Some(buffer)) => {
                    self.next = self.next.wrapping_add(1);
                    let number = u64::from(self.next);
                    let taken = buffer.data::<Shared>().and_then(|b| b.take(number));
                    if let Some(picture) = taken {
                        s.picture = Some(Arc::new(picture));
                    }
                    buffer.release();
                }
                Some(None) => s.picture = None,
                None => {}
            }
            let begins = !s.configured && !matches!(s.role, Role::None);
            s.configured |= begins;
            begins
        };
        if first {
            self.begin(id);
        }
        if let Some(page) = self.page_of(id) {
            self.place_keyboard();
            self.show(page);
        }
    }

    /// A window or menu was made and asks for its size.
    fn begin(&mut self, id: u32) {
        self.fit(id);
        let page = self.page_of(id);
        let serial = self.serial();
        let Some(s) = self.surfaces.get(&id) else {
            return;
        };
        if let Role::Menu {
            surface,
            menu,
            place,
            ..
        } = &s.role
        {
            if let Some(room) = page.and_then(|p| self.rooms.get(&p)) {
                Self::tell_scale(s, room.scale);
            }
            menu.configure(place.x, place.y, place.width, place.height);
            surface.configure(serial);
        }
    }

    /// Where a menu fits: on the page, if it can.
    fn place(&self, parent: u32, wish: &Wish) -> Place {
        let (cx, cy) = self.corner(parent);
        let geometry = self
            .surfaces
            .get(&parent)
            .map_or((0, 0), |s| (s.geometry.0, s.geometry.1));
        // The corner of the parent without its shadow.
        let from = (cx as i32 + geometry.0, cy as i32 + geometry.1);
        let room = self.page_of(parent).and_then(|p| self.rooms.get(&p));
        wish.place(from, room.map(|r| (r.width, r.height)))
    }

    fn gone(&mut self, id: u32) {
        let page = self.page_of(id);
        self.surfaces.remove(&id);
        if self.under == Some(id) {
            (self.under, self.pressed) = (None, 0);
        }
        if self.typed_into == Some(id) {
            self.typed_into = None;
        }
        self.place_keyboard();
        if let Some(page) = page {
            self.show(page);
        }
    }
}

// ----- menus

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Place {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// What a menu asks for (`xdg_positioner`).
#[derive(Clone, Default)]
struct Wish {
    size: (i32, i32),
    /// The part of the parent it belongs to.
    rect: (i32, i32, i32, i32),
    /// The side of that part, and the direction from there: -1, 0 or 1.
    anchor: (i32, i32),
    gravity: (i32, i32),
    offset: (i32, i32),
    may: u32,
}

impl Wish {
    fn along(&self, x: bool, flipped: bool) -> i32 {
        let (start, long, size, anchor, gravity, offset) = if x {
            let (r, a, g) = (self.rect, self.anchor.0, self.gravity.0);
            (r.0, r.2, self.size.0, a, g, self.offset.0)
        } else {
            let (r, a, g) = (self.rect, self.anchor.1, self.gravity.1);
            (r.1, r.3, self.size.1, a, g, self.offset.1)
        };
        let by = if flipped { -1 } else { 1 };
        let point = start + long * (anchor * by + 1) / 2;
        point + size * (gravity * by - 1) / 2 + offset * by
    }

    /// `from` is the parent's corner on a page of size `room`.
    fn place(&self, from: (i32, i32), room: Option<(i32, i32)>) -> Place {
        use xdg_positioner::ConstraintAdjustment as May;
        let may = May::from_bits_truncate(self.may);
        let axis = |x: bool, from: i32, room: Option<i32>, flip: May, slide: May, resize: May| {
            let long = if x { self.size.0 } else { self.size.1 };
            let at = self.along(x, false);
            let Some(room) = room else { return (at, long) };
            let fits = |at: i32| at + from >= 0 && at + from + long <= room;
            if fits(at) {
                return (at, long);
            }
            if may.contains(flip) && fits(self.along(x, true)) {
                return (self.along(x, true), long);
            }
            if may.contains(slide) && long <= room {
                return (at.clamp(-from, room - long - from), long);
            }
            if may.contains(resize) {
                let start = at.max(-from);
                let end = (at + long).min(room - from);
                return (start, (end - start).max(1));
            }
            (at, long)
        };
        let (x, width) = axis(
            true,
            from.0,
            room.map(|r| r.0),
            May::FlipX,
            May::SlideX,
            May::ResizeX,
        );
        let (y, height) = axis(
            false,
            from.1,
            room.map(|r| r.1),
            May::FlipY,
            May::SlideY,
            May::ResizeY,
        );
        Place {
            x,
            y,
            width,
            height,
        }
    }
}

// ----- shared memory

struct Shared {
    file: Arc<File>,
    offset: i32,
    width: i32,
    height: i32,
    stride: i32,
    opaque: bool,
}

impl Shared {
    /// Copies the picture. Read, not mapped: a file that got shorter is an
    /// error then, not a crash.
    fn take(&self, number: u64) -> Option<Picture> {
        let sound = (1..=LARGEST).contains(&self.width)
            && (1..=LARGEST).contains(&self.height)
            && self.offset >= 0
            && self.stride >= self.width * 4
            && self.stride <= LARGEST * 8;
        if !sound {
            return None;
        }
        let (line, stride) = (self.width as usize * 4, self.stride as usize);
        let rows = self.height as usize;
        let mut pixels = vec![0u8; stride * (rows - 1) + line];
        self.file
            .read_exact_at(&mut pixels, self.offset as u64)
            .ok()?;
        if stride != line {
            for row in 1..rows {
                pixels.copy_within(row * stride..row * stride + line, row * line);
            }
            pixels.truncate(rows * line);
        }
        if self.opaque {
            for p in pixels.as_chunks_mut::<4>().0 {
                p[3] = 255;
            }
        }
        Some(Picture {
            width: self.width as u32,
            height: self.height as u32,
            pixels,
            number,
        })
    }
}

// ----- protocol

macro_rules! global {
    ($what:ty, |$state:ident, $made:ident| $then:block) => {
        impl GlobalDispatch<$what, ()> for State {
            fn bind(
                $state: &mut Self,
                _: &DisplayHandle,
                _: &Client,
                new: New<$what>,
                _: &(),
                init: &mut DataInit<'_, Self>,
            ) {
                let $made = init.init(new, ());
                $then
            }
        }
    };
    ($what:ty) => {
        global!($what, |_state, _made| {});
    };
}

macro_rules! requests {
    ($what:ty, $data:ty, |$state:ident, $on:ident, $request:ident, $known:ident, $init:ident| $then:block) => {
        impl Dispatch<$what, $data> for State {
            fn request(
                $state: &mut Self,
                _: &Client,
                $on: &$what,
                $request: <$what as Resource>::Request,
                $known: &$data,
                _: &DisplayHandle,
                $init: &mut DataInit<'_, Self>,
            ) $then
        }
    };
}

/// The number of a surface here.
fn number(surface: &WlSurface) -> u32 {
    surface.data::<u32>().copied().unwrap_or_default()
}

global!(WlCompositor);
requests!(WlCompositor, (), |state, _on, request, _known, init| {
    match request {
        wl_compositor::Request::CreateSurface { id } => {
            state.next = state.next.wrapping_add(1);
            let n = state.next;
            let surface = init.init(id, n);
            state.surfaces.insert(
                n,
                Surface {
                    surface,
                    pending: Pending::default(),
                    waiting: Vec::new(),
                    since: Instant::now(),
                    picture: None,
                    scale: 1,
                    size: None,
                    geometry: (0, 0, 0, 0),
                    fraction: None,
                    role: Role::None,
                    configured: false,
                },
            );
        }
        wl_compositor::Request::CreateRegion { id } => {
            init.init(id, ());
        }
        _ => {}
    }
});
requests!(WlRegion, (), |_state, _on, request, _known, _init| {
    let _: wl_region::Request = request;
});

impl Dispatch<WlSurface, u32> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlSurface,
        request: wl_surface::Request,
        id: &u32,
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let wl_surface::Request::Commit = request {
            state.commit(*id);
            return;
        }
        let Some(s) = state.surfaces.get_mut(id) else {
            // A callback of a surface that is gone never comes.
            if let wl_surface::Request::Frame { callback } = request {
                init.init(callback, ());
            }
            return;
        };
        match request {
            wl_surface::Request::Attach { buffer, .. } => s.pending.buffer = Some(buffer),
            wl_surface::Request::Frame { callback } => {
                let callback = init.init(callback, ());
                s.pending.waiting.push(callback);
            }
            wl_surface::Request::SetBufferScale { scale } => {
                s.pending.scale = Some(scale.clamp(1, 16));
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, _: &WlSurface, id: &u32) {
        state.gone(*id);
    }
}
requests!(WlCallback, (), |_state, _on, request, _known, _init| {
    let _: wl_callback::Request = request;
});

global!(WlShm, |_state, made| {
    made.format(wl_shm::Format::Argb8888);
    made.format(wl_shm::Format::Xrgb8888);
});
requests!(WlShm, (), |_state, _on, request, _known, init| {
    if let wl_shm::Request::CreatePool { id, fd, .. } = request {
        init.init(id, Arc::new(File::from(fd)));
    }
});
requests!(WlShmPool, Arc<File>, |_state, on, request, file, init| {
    if let wl_shm_pool::Request::CreateBuffer {
        id,
        offset,
        width,
        height,
        stride,
        format,
    } = request
    {
        let opaque = match format {
            WEnum::Value(wl_shm::Format::Argb8888) => false,
            WEnum::Value(wl_shm::Format::Xrgb8888) => true,
            _ => {
                on.post_error(wl_shm::Error::InvalidFormat, "unknown format");
                return;
            }
        };
        let shared = Shared {
            file: Arc::clone(file),
            offset,
            width,
            height,
            stride,
            opaque,
        };
        init.init(id, shared);
    }
});
requests!(WlBuffer, Shared, |_state, _on, request, _known, _init| {
    let _: wl_buffer::Request = request;
});

global!(WlOutput, |_state, made| {
    // 96 pixels per inch. Where the desktop has no settings to read, WebKit
    // works this out itself, and with a size of 0 all lengths in a page were
    // broken.
    made.geometry(
        0,
        0,
        1016,
        572,
        wl_output::Subpixel::None,
        "夜读".into(),
        "夜读".into(),
        wl_output::Transform::Normal,
    );
    made.mode(wl_output::Mode::Current, 3840, 2160, 60_000);
    if made.version() >= 2 {
        made.scale(1);
        made.done();
    }
});
requests!(WlOutput, (), |_state, _on, request, _known, _init| {
    let _: wl_output::Request = request;
});

// ----- windows

global!(XdgWmBase);
requests!(XdgWmBase, (), |state, _on, request, _known, init| {
    match request {
        xdg_wm_base::Request::CreatePositioner { id } => {
            init.init(id, Mutex::new(Wish::default()));
        }
        xdg_wm_base::Request::GetXdgSurface { id, surface } => {
            let n = number(&surface);
            init.init(id, n);
            if let Some(s) = state.surfaces.get_mut(&n) {
                s.configured = false;
            }
        }
        _ => {}
    }
});

requests!(
    XdgPositioner,
    Mutex<Wish>,
    |_state, _on, request, wish, _init| {
        use xdg_positioner::{Anchor, Gravity, Request};
        let mut w = locked(wish);
        match request {
            Request::SetSize { width, height } => w.size = (width.max(1), height.max(1)),
            Request::SetAnchorRect {
                x,
                y,
                width,
                height,
            } => w.rect = (x, y, width.max(0), height.max(0)),
            Request::SetAnchor {
                anchor: WEnum::Value(a),
            } => {
                let x = match a {
                    Anchor::Left | Anchor::TopLeft | Anchor::BottomLeft => -1,
                    Anchor::Right | Anchor::TopRight | Anchor::BottomRight => 1,
                    _ => 0,
                };
                let y = match a {
                    Anchor::Top | Anchor::TopLeft | Anchor::TopRight => -1,
                    Anchor::Bottom | Anchor::BottomLeft | Anchor::BottomRight => 1,
                    _ => 0,
                };
                w.anchor = (x, y);
            }
            Request::SetGravity {
                gravity: WEnum::Value(g),
            } => {
                let x = match g {
                    Gravity::Left | Gravity::TopLeft | Gravity::BottomLeft => -1,
                    Gravity::Right | Gravity::TopRight | Gravity::BottomRight => 1,
                    _ => 0,
                };
                let y = match g {
                    Gravity::Top | Gravity::TopLeft | Gravity::TopRight => -1,
                    Gravity::Bottom | Gravity::BottomLeft | Gravity::BottomRight => 1,
                    _ => 0,
                };
                w.gravity = (x, y);
            }
            Request::SetConstraintAdjustment {
                constraint_adjustment,
            } => {
                w.may = match constraint_adjustment {
                    WEnum::Value(v) => v.bits(),
                    WEnum::Unknown(v) => v,
                };
            }
            Request::SetOffset { x, y } => w.offset = (x, y),
            _ => {}
        }
    }
);

requests!(XdgSurface, u32, |state, on, request, id, init| {
    match request {
        xdg_surface::Request::GetToplevel { id: new } => {
            let window = init.init(new, *id);
            if let Some(s) = state.surfaces.get_mut(id) {
                s.role = Role::Window {
                    surface: on.clone(),
                    window,
                    page: None,
                };
            }
        }
        xdg_surface::Request::GetPopup {
            id: new,
            parent,
            positioner,
        } => {
            let menu = init.init(new, *id);
            let parent = parent.and_then(|p| p.data::<u32>().copied());
            let wish = positioner.data::<Mutex<Wish>>().map(|w| locked(w).clone());
            let (Some(parent), Some(wish)) = (parent, wish) else {
                menu.popup_done();
                return;
            };
            let place = state.place(parent, &wish);
            if let Some(s) = state.surfaces.get_mut(id) {
                s.role = Role::Menu {
                    surface: on.clone(),
                    menu,
                    parent,
                    place,
                    takes_keys: false,
                };
            }
        }
        xdg_surface::Request::SetWindowGeometry {
            x,
            y,
            width,
            height,
        } => {
            if let Some(s) = state.surfaces.get_mut(id) {
                s.geometry = (x, y, width, height);
            }
        }
        _ => {}
    }
});

impl State {
    fn without_role(&mut self, id: u32) {
        let page = self.page_of(id);
        if let Some(s) = self.surfaces.get_mut(&id) {
            s.role = Role::None;
            s.picture = None;
            s.configured = false;
        }
        if self.under == Some(id) {
            self.leave_surface();
        }
        self.place_keyboard();
        if let Some(page) = page {
            self.show(page);
        }
    }
}

requests!(XdgToplevel, u32, |state, _on, request, id, _init| {
    match request {
        xdg_toplevel::Request::SetTitle { title } => {
            let named = title.strip_prefix(TITLE).and_then(|n| n.parse().ok());
            if let Some(Surface {
                role: Role::Window { page, .. },
                ..
            }) = state.surfaces.get_mut(id)
                && page.is_none()
            {
                *page = named;
            }
        }
        // It is as large as its room, whatever it asks for.
        xdg_toplevel::Request::SetFullscreen { .. }
        | xdg_toplevel::Request::UnsetFullscreen
        | xdg_toplevel::Request::SetMaximized
        | xdg_toplevel::Request::UnsetMaximized => state.fit(*id),
        xdg_toplevel::Request::Destroy => state.without_role(*id),
        _ => {}
    }
});

requests!(XdgPopup, u32, |state, on, request, id, _init| {
    match request {
        xdg_popup::Request::Grab { .. } => {
            if let Some(Surface {
                role: Role::Menu { takes_keys, .. },
                ..
            }) = state.surfaces.get_mut(id)
            {
                *takes_keys = true;
            }
        }
        xdg_popup::Request::Reposition { positioner, token } => {
            let parent = match state.surfaces.get(id).map(|s| &s.role) {
                Some(Role::Menu { parent, .. }) => *parent,
                _ => return,
            };
            let Some(wish) = positioner.data::<Mutex<Wish>>().map(|w| locked(w).clone()) else {
                return;
            };
            let to = state.place(parent, &wish);
            let serial = state.serial();
            if let Some(Surface {
                role: Role::Menu { surface, place, .. },
                ..
            }) = state.surfaces.get_mut(id)
            {
                *place = to;
                on.repositioned(token);
                on.configure(to.x, to.y, to.width, to.height);
                surface.configure(serial);
            }
        }
        xdg_popup::Request::Destroy => state.without_role(*id),
        _ => {}
    }
});

// ----- sizes that differ from the picture's

global!(WpViewporter);
requests!(WpViewporter, (), |_state, _on, request, _known, init| {
    if let wp_viewporter::Request::GetViewport { id, surface } = request {
        init.init(id, number(&surface));
    }
});
requests!(WpViewport, u32, |state, _on, request, id, _init| {
    let Some(s) = state.surfaces.get_mut(id) else {
        return;
    };
    match request {
        wp_viewport::Request::SetDestination { width, height } => {
            s.pending.size = Some((width > 0 && height > 0).then_some((width, height)));
        }
        wp_viewport::Request::Destroy => s.pending.size = Some(None),
        _ => {}
    }
});
global!(WpFractionalScaleManagerV1);
requests!(
    WpFractionalScaleManagerV1,
    (),
    |state, _on, request, _known, init| {
        if let scale_manager::Request::GetFractionalScale { id, surface } = request {
            let n = number(&surface);
            let made = init.init(id, n);
            if let Some(s) = state.surfaces.get_mut(&n) {
                s.fraction = Some(made);
            }
        }
    }
);
requests!(
    WpFractionalScaleV1,
    u32,
    |state, _on, request, id, _init| {
        if let wp_fractional_scale_v1::Request::Destroy = request
            && let Some(s) = state.surfaces.get_mut(id)
        {
            s.fraction = None;
        }
    }
);

// ----- pointer and keyboard

global!(WlSeat, |_state, made| {
    made.capabilities(wl_seat::Capability::Pointer | wl_seat::Capability::Keyboard);
    if made.version() >= 2 {
        made.name("夜读".into());
    }
});
requests!(WlSeat, (), |state, _on, request, _known, init| {
    match request {
        wl_seat::Request::GetPointer { id } => {
            let pointer = init.init(id, ());
            state.pointers.push(pointer);
        }
        wl_seat::Request::GetKeyboard { id } => {
            let keyboard = init.init(id, ());
            let (map, size) = &state.keymap;
            keyboard.keymap(wl_keyboard::KeymapFormat::XkbV1, map.as_fd(), *size);
            if keyboard.version() >= 4 {
                // 夜读 repeats keys itself.
                keyboard.repeat_info(0, 0);
            }
            state.keyboards.push(keyboard);
            // Whoever asks late is told as well.
            state.typed_into = None;
            state.place_keyboard();
        }
        _ => {}
    }
});

impl Dispatch<WlPointer, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlPointer,
        request: wl_pointer::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        // The arrow stands for a pointer the page draws itself.
        if let wl_pointer::Request::SetCursor { surface, .. } = request {
            state.look(surface.map(|_| Shape::Default));
        }
    }
    fn destroyed(state: &mut Self, _: ClientId, pointer: &WlPointer, _: &()) {
        state.pointers.retain(|p| p != pointer);
    }
}
impl Dispatch<WlKeyboard, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlKeyboard,
        _: wl_keyboard::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
    fn destroyed(state: &mut Self, _: ClientId, keyboard: &WlKeyboard, _: &()) {
        state.keyboards.retain(|k| k != keyboard);
    }
}

impl State {
    fn look(&mut self, cursor: Option<Shape>) {
        let Some(page) = self.under.and_then(|id| self.page_of(id)) else {
            return;
        };
        let changed = locked(&self.pages)
            .get_mut(&page)
            .is_some_and(|s| std::mem::replace(&mut s.cursor, cursor) != cursor);
        if changed {
            (self.news)(News::Drawn(page));
        }
    }
}

global!(WpCursorShapeManagerV1);
requests!(
    WpCursorShapeManagerV1,
    (),
    |_state, _on, request, _known, init| {
        match request {
            shape_manager::Request::GetPointer {
                cursor_shape_device,
                ..
            }
            | shape_manager::Request::GetTabletToolV2 {
                cursor_shape_device,
                ..
            } => {
                init.init(cursor_shape_device, ());
            }
            _ => {}
        }
    }
);
requests!(
    WpCursorShapeDeviceV1,
    (),
    |state, _on, request, _known, _init| {
        if let shape_device::Request::SetShape {
            shape: WEnum::Value(shape),
            ..
        } = request
        {
            state.look(Some(shape));
        }
    }
);

// ----- text of input methods

/// Whether the page takes text now, and what it says next.
#[derive(Default)]
struct Typing {
    on: bool,
    next: bool,
    rect: [i32; 4],
    commits: u32,
}

global!(ZwpTextInputManagerV3);
requests!(
    ZwpTextInputManagerV3,
    (),
    |state, _on, request, _known, init| {
        if let input_manager::Request::GetTextInput { id, .. } = request {
            let input = init.init(id, Mutex::<Typing>::default());
            if let Some(s) = state.typed_into.and_then(|id| state.surfaces.get(&id)) {
                input.enter(&s.surface);
            }
            state.inputs.push(input);
        }
    }
);
impl Dispatch<ZwpTextInputV3, Mutex<Typing>> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpTextInputV3,
        request: text_input::Request,
        typing: &Mutex<Typing>,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let mut t = locked(typing);
        match request {
            text_input::Request::Enable => t.next = true,
            text_input::Request::Disable => t.next = false,
            text_input::Request::SetCursorRectangle {
                x,
                y,
                width,
                height,
            } => t.rect = [x, y, width, height],
            text_input::Request::Commit => {
                t.commits = t.commits.wrapping_add(1);
                t.on = t.next;
                let now = t.on.then_some(t.rect);
                drop(t);
                let page = state.typed_into.and_then(|id| state.page_of(id));
                let Some(page) = page.or(state.focus) else {
                    return;
                };
                let changed = locked(&state.pages)
                    .get_mut(&page)
                    .is_some_and(|s| std::mem::replace(&mut s.typing, now) != now);
                if changed {
                    (state.news)(News::Drawn(page));
                }
            }
            _ => {}
        }
    }
    fn destroyed(state: &mut Self, _: ClientId, input: &ZwpTextInputV3, _: &Mutex<Typing>) {
        state.inputs.retain(|i| i != input);
    }
}

// ----- copy and paste

global!(WlDataDeviceManager);
requests!(
    WlDataDeviceManager,
    (),
    |state, _on, request, _known, init| {
        match request {
            wl_data_device_manager::Request::CreateDataSource { id } => {
                init.init(id, Mutex::new(Vec::<String>::new()));
            }
            wl_data_device_manager::Request::GetDataDevice { id, .. } => {
                let device = init.init(id, ());
                state.devices.push(device);
            }
            _ => {}
        }
    }
);
requests!(
    WlDataSource,
    Mutex<Vec<String>>,
    |_state, _on, request, kinds, _init| {
        if let wl_data_source::Request::Offer { mime_type } = request {
            locked(kinds).push(mime_type);
        }
    }
);
impl Dispatch<WlDataDevice, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlDataDevice,
        request: wl_data_device::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        match request {
            // Nothing can be dragged out of a page.
            wl_data_device::Request::StartDrag {
                source: Some(source),
                ..
            } => {
                source.cancelled();
            }
            wl_data_device::Request::SetSelection {
                source: Some(source),
                ..
            } => {
                state.copied(&source);
                state.copied_from = Some(source);
            }
            _ => {}
        }
    }
    fn destroyed(state: &mut Self, _: ClientId, device: &WlDataDevice, _: &()) {
        state.devices.retain(|d| d != device);
    }
}
requests!(
    WlDataOffer,
    Arc<str>,
    |_state, _on, request, text, _init| {
        if let wl_data_offer::Request::Receive { fd, .. } = request {
            let text = Arc::clone(text);
            // Whoever reads may be slow.
            std::thread::spawn(move || {
                let _ = File::from(fd).write_all(text.as_bytes());
            });
        }
    }
);

impl State {
    fn copied(&mut self, source: &WlDataSource) {
        let kinds = source
            .data::<Mutex<Vec<String>>>()
            .map(|k| locked(k).clone());
        let kinds = kinds.unwrap_or_default();
        let known = [TEXT, "UTF8_STRING", "text/plain"];
        let Some(kind) = known.iter().find(|k| kinds.iter().any(|x| x == *k)) else {
            return;
        };
        let mut ends = [0; 2];
        // SAFETY: room for two descriptors, which are owned from here on.
        if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return;
        }
        let (read, write) = unsafe { (File::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) };
        source.send((*kind).into(), write.as_fd());
        // The client writes once it is told, and may be slow.
        let Some(page) = self
            .typed_into
            .and_then(|id| self.page_of(id))
            .or(self.focus)
        else {
            return;
        };
        let news = Arc::clone(&self.news);
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let read = read.take(LONGEST_COPY).read_to_end(&mut text);
            if read.is_ok() && !text.is_empty() {
                news(News::Copied(
                    page,
                    String::from_utf8_lossy(&text).into_owned(),
                ));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn below(may: u32) -> Wish {
        Wish {
            size: (100, 200),
            rect: (10, 20, 60, 30),
            anchor: (-1, 1),
            gravity: (1, 1),
            offset: (0, 0),
            may,
        }
    }

    #[test]
    fn a_menu_opens_below_its_button() {
        let place = below(0).place((0, 0), Some((800, 600)));
        assert_eq!((place.x, place.y), (10, 50));
        assert_eq!((place.width, place.height), (100, 200));
    }

    #[test]
    fn a_menu_without_room_below_opens_above() {
        use xdg_positioner::ConstraintAdjustment as May;
        let mut wish = below((May::FlipY | May::SlideX).bits());
        wish.rect = (750, 550, 40, 30);
        let place = wish.place((0, 0), Some((800, 600)));
        assert_eq!((place.x, place.y), (700, 350));
    }

    #[test]
    fn a_menu_larger_than_the_page_is_cut() {
        use xdg_positioner::ConstraintAdjustment as May;
        let mut wish = below((May::SlideY | May::ResizeY).bits());
        wish.size.1 = 900;
        let place = wish.place((0, 0), Some((800, 600)));
        assert_eq!((place.y, place.height), (50, 550));
    }

    #[test]
    fn lines_of_a_picture_lose_their_padding() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&[9, 1, 2, 3, 0, 7, 7, 7, 7, 4, 5, 6, 0])
            .unwrap();
        let shared = Shared {
            file: Arc::new(file),
            offset: 1,
            width: 1,
            height: 2,
            stride: 8,
            opaque: true,
        };
        let taken = shared.take(1).unwrap();
        assert_eq!(taken.pixels, [1, 2, 3, 255, 4, 5, 6, 255]);
        let short = Shared {
            height: 9,
            ..shared
        };
        assert!(short.take(2).is_none());
    }
}
