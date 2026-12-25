//! A website inside the main window, on Windows (docs/comics-plan.md §7).
//!
//! WebView2 is a child window under what GPUI draws: GPUI's layer is on top
//! and clear where nothing is painted. Only clicks need help: a hole in the
//! child window lets them through to a popup above it.
//!
//! WebView2 calls back in the middle of anything, so every callback only puts
//! an [`Event`] into a channel.

use super::{Event, Photo, Role, Taken};
use async_channel::{Receiver, Sender};
use gpui::{App, Bounds, FocusHandle, Hitbox, KeyDownEvent, Keystroke, Modifiers, Pixels, Window};
use hanstat_comics::web::{self, Trouble};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, CallDevToolsProtocolMethodCompletedHandler,
    CapturePreviewCompletedHandler, HistoryChangedEventHandler,
    LaunchingExternalUriSchemeEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, ProcessFailedEventHandler,
    ServerCertificateErrorDetectedEventHandler, SourceChangedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, RGN_DIFF, SetWindowRgn,
};
use windows::Win32::System::Com::{STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{BOOL, HSTRING, Interface, PWSTR};
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

pub struct WebPage {
    view: wry::WebView,
    /// After the view, which needs it until its end.
    _context: Box<wry::WebContext>,
    place: Cell<(i32, i32, i32, i32)>,
    holes: RefCell<Vec<Hole>>,
    shown: Cell<bool>,
    enabled: Cell<bool>,
}

/// Left of everything a window shows.
const FAR: i32 = -20_000;

/// Place, size and corner radius.
type Hole = (i32, i32, i32, i32, i32);

struct Parent(isize);

impl raw_window_handle::HasWindowHandle for Parent {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let hwnd = std::num::NonZeroIsize::new(self.0)
            .ok_or(raw_window_handle::HandleError::Unavailable)?;
        let raw = raw_window_handle::Win32WindowHandle::new(hwnd).into();
        // SAFETY: the main window lives as long as the app's event loop.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) })
    }
}

/// What a failed load says. `None`: it was stopped.
fn trouble(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> Option<Trouble> {
    Some(match status {
        COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED => return None,
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID
        | COREWEBVIEW2_WEB_ERROR_STATUS_CLIENT_CERTIFICATE_CONTAINS_ERRORS => Trouble::Certificate,
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => Trouble::NoSuchSite,
        COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => Trouble::Offline,
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => Trouble::Slow,
        _ => Trouble::Silent,
    })
}

impl WebPage {
    /// Pumps messages until the browser runs, so nothing of the app may be
    /// borrowed here.
    pub fn new(
        parent: isize,
        profile: PathBuf,
        taken: Taken,
        role: Role,
        out: Sender<Event>,
    ) -> Result<Self, String> {
        let hidden = matches!(role, Role::Hidden(_));
        let mut context = Box::new(wry::WebContext::new(Some(profile)));
        let send = move |out: &Sender<Event>, event| {
            let _ = out.try_send(event);
        };
        let (ipc, title, opened) = (out.clone(), out.clone(), out.clone());
        let (refused, download) = (out.clone(), out.clone());
        let view = WebViewBuilder::new_with_web_context(&mut context)
            .with_initialization_script(match role {
                Role::Shown(script) => format!("{}\n{script}", web::SCRIPT),
                Role::Hidden(script) => script,
            })
            // Pages that set no colour count on it.
            .with_background_color((255, 255, 255, 255))
            .with_visible(hidden)
            .with_focused(false)
            .with_devtools(cfg!(debug_assertions))
            .with_general_autofill_enabled(false)
            .with_browser_accelerator_keys(false)
            .with_default_context_menus(false)
            .with_permission_handler(|_| wry::PermissionResponse::Deny)
            .with_download_started_handler(move |_, _| {
                send(&download, Event::Download);
                false
            })
            .with_navigation_handler(move |url| {
                let good = url == "about:blank" || web::allowed(&url);
                if !good {
                    send(&refused, Event::Blocked);
                }
                good
            })
            .with_new_window_req_handler(move |url, _| {
                send(&opened, Event::NewWindow(url));
                wry::NewWindowResponse::Deny
            })
            .with_document_title_changed_handler(move |t| send(&title, Event::Title(t)))
            .with_ipc_handler(move |m| send(&ipc, Event::Message(m.into_body())))
            .build_as_child(&Parent(parent))
            .map_err(|e| e.to_string())?;
        // SAFETY: COM calls on the thread that made the view; the handlers own
        // what they use.
        unsafe { listen(&view, taken, &out) }.map_err(|e| e.to_string())?;
        let page = Self {
            view,
            _context: context,
            place: Cell::default(),
            holes: RefCell::default(),
            shown: Cell::new(hidden),
            enabled: Cell::new(true),
        };
        if hidden {
            page.put(FAR, 0, 1280, 900);
            page.enable(false);
        }
        Ok(page)
    }

    /// Out of sight, but drawing: a hidden page stops its timers.
    pub fn park(&self, screen: f32) {
        let (_, y, w, h) = self.place.get();
        let least = (1280.0 * screen) as i32;
        let (w, h) = if w > 1 {
            (w, h)
        } else {
            (least, least * 2 / 3)
        };
        self.put(FAR, y, w, h);
        self.show(true);
    }

    fn put(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        let moved = self.place.replace((x, y, w, h)) != (x, y, w, h);
        if moved {
            let _ = self.view.set_bounds(wry::Rect {
                position: PhysicalPosition::new(x, y).into(),
                size: PhysicalSize::new(w, h).into(),
            });
        }
        moved
    }

    pub fn load(&self, url: &str) {
        if web::allowed(url) {
            let _ = self.view.load_url(url);
        }
    }

    pub fn reload(&self) {
        // SAFETY: as everywhere here, a COM call on the view's own thread.
        let _ = unsafe { self.view.webview().Reload() };
    }

    pub fn stop(&self) {
        let _ = unsafe { self.view.webview().Stop() };
    }

    pub fn back(&self) {
        let _ = unsafe { self.view.webview().GoBack() };
    }

    pub fn forward(&self) {
        let _ = unsafe { self.view.webview().GoForward() };
    }

    pub fn run(&self, script: &str) {
        let _ = self.view.evaluate_script(script);
    }

    /// How far the page is scrolled down.
    pub fn scrolled(&self) -> Receiver<f64> {
        let (send, answer) = async_channel::bounded(1);
        let _ = self
            .view
            .evaluate_script_with_callback("window.scrollY", move |y| {
                let _ = send.try_send(y.parse().unwrap_or(0.0));
            });
        answer
    }

    pub fn show(&self, on: bool) {
        if self.shown.replace(on) != on {
            let _ = self.view.set_visible(on);
            let _ = self.view.set_memory_usage_level(if on {
                wry::MemoryUsageLevel::Normal
            } else {
                wry::MemoryUsageLevel::Low
            });
        }
    }

    /// Whether clicks go to the page at all: not while a menu is open.
    pub fn enable(&self, on: bool) {
        if self.enabled.replace(on) != on {
            let _ = unsafe { EnableWindow(self.view.hwnd(), on) };
        }
    }

    pub fn focus(&self) {
        let _ = self.view.focus();
    }

    /// Presses a key in the page, by its DOM name.
    pub fn press(&self, key: &str) {
        let code = match key {
            " " => 0x20,
            "PageUp" => 0x21,
            "PageDown" => 0x22,
            "End" => 0x23,
            "Home" => 0x24,
            "ArrowLeft" => 0x25,
            "ArrowUp" => 0x26,
            "ArrowRight" => 0x27,
            "ArrowDown" => 0x28,
            _ => return,
        };
        for kind in ["keyDown", "keyUp"] {
            let mut what = serde_json::json!({
                "type": kind, "key": key, "windowsVirtualKeyCode": code,
                "code": if key == " " { "Space" } else { key },
            });
            if key == " " && kind == "keyDown" {
                what["text"] = " ".into();
            }
            self.devtools("Input.dispatchKeyEvent", what);
        }
    }

    /// Gives the keyboard back to 夜读.
    pub fn leave(&self) {
        let _ = self.view.focus_parent();
    }

    /// The main window was moved: the browser places its own menus by it.
    pub fn moved(&self) {
        let _ = unsafe { self.view.controller().NotifyParentWindowPositionChanged() };
    }

    /// Where the page is, and the parts of it that belong to something above
    /// it, with the radius of their corners.
    pub fn place(&self, area: Bounds<Pixels>, screen: f32, above: &[(Bounds<Pixels>, f32)]) {
        let on = |v: Pixels| (f32::from(v) * screen).round() as i32;
        let (x, y) = (on(area.left()), on(area.top()));
        let (w, h) = (
            (on(area.right()) - x).max(1),
            (on(area.bottom()) - y).max(1),
        );
        let moved = self.put(x, y, w, h);
        let holes: Vec<_> = above
            .iter()
            .map(|(b, r)| {
                let (l, t) = (on(b.left()) - x, on(b.top()) - y);
                (
                    l,
                    t,
                    on(b.right()) - x,
                    on(b.bottom()) - y,
                    (r * 2.0 * screen) as i32,
                )
            })
            .filter(|b| b.2 > 0 && b.3 > 0 && b.0 < w && b.1 < h)
            .collect();
        if *self.holes.borrow() == holes && !(moved && !holes.is_empty()) {
            return;
        }
        // SAFETY: regions made here are deleted here, but for the last one,
        // which the window owns from then on.
        unsafe {
            let hwnd = self.view.hwnd();
            if holes.is_empty() {
                SetWindowRgn(hwnd, None, true);
            } else {
                let whole = CreateRectRgn(0, 0, w, h);
                for &(l, t, r, b, round) in &holes {
                    let hole = CreateRoundRectRgn(l, t, r + 1, b + 1, round, round);
                    CombineRgn(Some(whole), Some(whole), Some(hole), RGN_DIFF);
                    let _ = DeleteObject(hole.into());
                }
                SetWindowRgn(hwnd, Some(whole), true);
            }
        }
        *self.holes.borrow_mut() = holes;
    }

    /// Windows draws the page under the window.
    pub fn paint(
        &self,
        _: Bounds<Pixels>,
        _: &Hitbox,
        _: &FocusHandle,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    /// The visible page.
    pub fn capture(&self) -> Receiver<Result<Photo, String>> {
        let (send, answer) = async_channel::bounded(1);
        let failed = send.clone();
        // SAFETY: the stream is only read once WebView2 has written it.
        let begun = unsafe {
            (|| {
                let stream =
                    SHCreateMemStream(None).ok_or_else(windows::core::Error::from_thread)?;
                let written = stream.clone();
                let done = CapturePreviewCompletedHandler::create(Box::new(move |result| {
                    let read = || -> windows::core::Result<Photo> {
                        result?;
                        let mut about = STATSTG::default();
                        written.Stat(&mut about, STATFLAG_NONAME)?;
                        let mut bytes = vec![0u8; about.cbSize as usize];
                        written.Seek(0, STREAM_SEEK_SET, None)?;
                        let size = bytes.len() as u32;
                        written.Read(bytes.as_mut_ptr().cast(), size, None).ok()?;
                        Ok(Photo::Jpeg(bytes))
                    };
                    let _ = send.try_send(read().map_err(|e| e.to_string()));
                    Ok(())
                }));
                let jpeg = COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG;
                self.view.webview().CapturePreview(jpeg, &stream, &done)
            })()
        };
        if let Err(e) = begun {
            let _ = failed.try_send(Err(e.to_string()));
        }
        answer
    }

    /// Deletes everything a site keeps here, cookies of its whole domain included.
    pub fn clear_site(&self, origins: &[&str]) {
        for origin in origins {
            let what = serde_json::json!({ "origin": origin, "storageTypes": "all" });
            self.devtools("Storage.clearDataForOrigin", what);
        }
        let view = self.view.webview().clone();
        // The call above leaves those that belong to more than one host.
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, json| {
            let known: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
            for c in known["cookies"].as_array().into_iter().flatten() {
                let which = serde_json::json!({
                    "name": c["name"], "domain": c["domain"], "path": c["path"],
                });
                let which = HSTRING::from(which.to_string());
                let method = windows::core::h!("Network.deleteCookies");
                let done =
                    CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
                let _ = unsafe { view.CallDevToolsProtocolMethod(method, &which, &done) };
            }
            Ok(())
        }));
        let what = HSTRING::from(serde_json::json!({ "urls": origins }).to_string());
        let method = windows::core::h!("Network.getCookies");
        let _ = unsafe {
            let view = self.view.webview();
            view.CallDevToolsProtocolMethod(method, &what, &done)
        };
    }

    pub fn clear_all(&self) {
        let _ = self.view.clear_all_browsing_data();
    }

    fn devtools(&self, method: &str, what: serde_json::Value) -> Receiver<Result<String, String>> {
        let (send, answer) = async_channel::bounded(1);
        let failed = send.clone();
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |r, json| {
            let _ = send.try_send(r.map(|()| json).map_err(|e| e.to_string()));
            Ok(())
        }));
        let (method, what) = (HSTRING::from(method), HSTRING::from(what.to_string()));
        let view = self.view.webview();
        if let Err(e) = unsafe { view.CallDevToolsProtocolMethod(&method, &what, &done) } {
            let _ = failed.try_send(Err(e.to_string()));
        }
        answer
    }
}

fn here(view: &ICoreWebView2) -> Event {
    let (mut url, mut back, mut forward) = (PWSTR::null(), BOOL::default(), BOOL::default());
    unsafe {
        let _ = view.Source(&mut url);
        let _ = view.CanGoBack(&mut back);
        let _ = view.CanGoForward(&mut forward);
    }
    Event::Here {
        url: take_pwstr(url),
        back: back.as_bool(),
        forward: forward.as_bool(),
    }
}

/// What wry has no handler for.
unsafe fn listen(
    view: &wry::WebView,
    taken: Taken,
    out: &Sender<Event>,
) -> windows::core::Result<()> {
    let (web, controller) = (view.webview(), view.controller());
    let mut token = 0;
    let tell = |out: &Sender<Event>| {
        let out = out.clone();
        move |event| {
            let _ = out.try_send(event);
        }
    };
    unsafe {
        // Not every version of WebView2 says so in the status.
        let bad_certificate = Rc::new(Cell::new(false));
        let say = tell(out);
        let bad = Rc::clone(&bad_certificate);
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                bad.set(false);
                let mut url = PWSTR::null();
                if let Some(args) = args {
                    args.Uri(&mut url)?;
                }
                say(Event::Leaving(take_pwstr(url)));
                Ok(())
            })),
            &mut token,
        )?;
        let say = tell(out);
        web.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |web, _| {
                if let Some(web) = web {
                    say(here(&web));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let say = tell(out);
        web.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |web, _| {
                if let Some(web) = web {
                    say(here(&web));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let say = tell(out);
        let bad = Rc::clone(&bad_certificate);
        web.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let (mut good, mut status) = (BOOL::default(), Default::default());
                args.IsSuccess(&mut good)?;
                args.WebErrorStatus(&mut status)?;
                let mut code = 0;
                if let Ok(args) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                    args.HttpStatusCode(&mut code)?;
                }
                if bad.get() {
                    status = COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID;
                }
                // A site's own error page is a page.
                let why = trouble(status).filter(|_| !good.as_bool() && code < 400);
                say(Event::Loaded(
                    why.map_or(Ok(()), |w| Err(w.text().to_owned())),
                ));
                Ok(())
            })),
            &mut token,
        )?;
        let say = tell(out);
        web.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = Default::default();
                args.ProcessFailedKind(&mut kind)?;
                if matches!(
                    kind,
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                        | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                        | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE
                ) {
                    say(Event::Crashed);
                }
                Ok(())
            })),
            &mut token,
        )?;
        // Older runtimes lack these two: they show a page of their own, and
        // ask before another app is opened.
        if let Ok(web) = web.cast::<ICoreWebView2_14>() {
            web.add_ServerCertificateErrorDetected(
                &ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, args| {
                    bad_certificate.set(true);
                    args.map_or(Ok(()), |args| {
                        args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL)
                    })
                })),
                &mut token,
            )?;
        }
        if let Ok(web) = web.cast::<ICoreWebView2_18>() {
            let say = tell(out);
            web.add_LaunchingExternalUriScheme(
                &LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, args| {
                    say(Event::Blocked);
                    args.map_or(Ok(()), |args| args.SetCancel(true))
                })),
                &mut token,
            )?;
        }
        let say = tell(out);
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let (mut kind, mut key) = (Default::default(), 0);
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut key)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                {
                    return Ok(());
                }
                let held = |key: u16| GetKeyState(i32::from(key)) < 0;
                let modifiers = Modifiers {
                    control: held(VK_CONTROL.0),
                    alt: held(VK_MENU.0),
                    shift: held(VK_SHIFT.0),
                    ..Default::default()
                };
                let Some(key) = key_name(key) else {
                    return Ok(());
                };
                let pressed = KeyDownEvent {
                    keystroke: Keystroke {
                        modifiers,
                        key,
                        key_char: None,
                    },
                    is_held: false,
                };
                let combo = crate::app::format_keystroke(&pressed).unwrap_or_default();
                if taken.borrow().contains(&combo.to_lowercase()) {
                    args.SetHandled(true)?;
                    say(Event::Key(pressed.keystroke));
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// GPUI's name of a key.
fn key_name(key: u32) -> Option<String> {
    let name = match key {
        0x30..=0x39 | 0x41..=0x5A => {
            return Some(char::from(key as u8).to_ascii_lowercase().into());
        }
        0x70..=0x87 => return Some(format!("f{}", key - 0x6F)),
        0x08 => "backspace",
        0x09 => "tab",
        0x0D => "enter",
        0x1B => "escape",
        0x20 => "space",
        0x21 => "pageup",
        0x22 => "pagedown",
        0x23 => "end",
        0x24 => "home",
        0x25 => "left",
        0x26 => "up",
        0x27 => "right",
        0x28 => "down",
        0x2D => "insert",
        0x2E => "delete",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        _ => return None,
    };
    Some(name.to_owned())
}

/// The window of the app, for [`WebPage::new`].
/// Everything websites left here, while no page is open.
pub fn clear_closed(profile: &Path) {
    let _ = std::fs::remove_dir_all(profile);
}

pub fn main_window(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(w) => Some(HWND(w.hwnd.get() as *mut _).0 as isize),
        _ => None,
    }
}
