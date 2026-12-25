//! A website inside the main window, on macOS (docs/comics-plan.md §7.6).
//!
//! A `WKWebView` lies under GPUI's view, which is clear where nothing is
//! painted. GPUI's view covers the window, so it is made to let clicks through
//! where the page is, but for what 夜读 shows above it.
//!
//! WebKit calls back in the middle of anything, so every callback only puts an
//! [`Event`] into a channel.

use super::{Event, Photo, Role, Taken};
use async_channel::{Receiver, Sender};
use block2::{DynBlock, RcBlock};
use gpui::{App, Bounds, FocusHandle, Hitbox, KeyDownEvent, Keystroke, Modifiers, Pixels, Window};
use hanstat_comics::web::{self, Trouble};
use objc2::rc::{Retained, Weak as WeakId};
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject, Sel};
use objc2::{
    AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, ffi,
    msg_send, sel,
};
use objc2_app_kit::{
    NSApplication, NSBitmapImageFileType, NSBitmapImageRep, NSEvent, NSEventMask,
    NSEventModifierFlags, NSEventType, NSImage, NSMenu, NSTrackingArea, NSTrackingAreaOptions,
    NSView, NSWindowOrderingMode,
};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSError, NSHTTPURLResponse, NSKeyValueChangeKey,
    NSKeyValueObservingOptions, NSNumber, NSObject, NSObjectNSKeyValueObserverRegistration,
    NSObjectProtocol, NSPoint, NSProcessInfo, NSRect, NSSize, NSString, NSURL, NSURLRequest,
};
use objc2_web_kit::*;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

/// Left of everything a window shows.
const FAR: f64 = -20_000.0;
/// Keeps an account of 夜读's own out of what is cleared here: on macOS all
/// WebViews of an app share one store.
const JJWXC: &str = "jjwxc";
/// What is watched of a page.
const WATCHED: [&str; 4] = ["URL", "title", "canGoBack", "canGoForward"];

fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("pages belong to the main thread")
}

// ----- the page's own view

define_class!(
    #[unsafe(super(WKWebView))]
    #[name = "YeduWebView"]
    struct WebView;

    impl WebView {
        /// No menu that saves pictures or opens windows.
        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, _event: &NSEvent) {
            menu.removeAllItems();
        }
    }
);

struct Watching {
    out: Sender<Event>,
    /// The address that was told last.
    told: RefCell<(String, bool, bool)>,
    /// The load that is about to replace the page, by its address in memory.
    begun: Cell<usize>,
    unshown: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "YeduWebWatcher"]
    #[ivars = Watching]
    struct Watcher;

    unsafe impl NSObjectProtocol for Watcher {}

    impl Watcher {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn changed(
            &self,
            key: Option<&NSString>,
            view: Option<&WKWebView>,
            _change: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>,
            _context: *mut c_void,
        ) {
            let Some(view) = view else { return };
            if key.is_some_and(|k| k.to_string() == "title") {
                let title = unsafe { view.title() };
                self.say(Event::Title(title.map(|t| t.to_string()).unwrap_or_default()));
            } else {
                self.here(view);
            }
        }
    }

    unsafe impl WKScriptMessageHandler for Watcher {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        unsafe fn message(&self, _: &WKUserContentController, message: &WKScriptMessage) {
            let body = unsafe { message.body() };
            if let Ok(text) = body.downcast::<NSString>() {
                self.say(Event::Message(text.to_string()));
            }
        }
    }

    unsafe impl WKNavigationDelegate for Watcher {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        unsafe fn may_go(
            &self,
            _: &WKWebView,
            action: &WKNavigationAction,
            decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let url = unsafe { action.request() }.URL().and_then(|u| u.absoluteString());
            let url = url.map(|u| u.to_string()).unwrap_or_default();
            let target = unsafe { action.targetFrame() };
            let whole = target.is_none_or(|f| unsafe { f.isMainFrame() });
            let inside = ["about:", "blob:", "data:"].iter().any(|s| url.starts_with(s));
            let good = web::allowed(&url) || url == "about:blank" || inside && !whole;
            // macOS 11.3.
            let knows = action.respondsToSelector(sel!(shouldPerformDownload));
            let saves = knows && unsafe { action.shouldPerformDownload() };
            if !good && whole {
                self.say(Event::Blocked);
            } else if saves {
                self.say(Event::Download);
            }
            decide.call((if good && !saves {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        unsafe fn may_show(
            &self,
            _: &WKWebView,
            answer: &WKNavigationResponse,
            decide: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            let http = unsafe { answer.response() }.downcast::<NSHTTPURLResponse>().ok();
            let kind = http.and_then(|r| {
                r.valueForHTTPHeaderField(&NSString::from_str("Content-Disposition"))
            });
            let saves = kind.is_some_and(|k| {
                k.to_string().trim_start().to_ascii_lowercase().starts_with("attachment")
            });
            let shows = unsafe { answer.canShowMIMEType() } && !saves;
            if !shows {
                self.say(Event::Download);
            }
            decide.call((if shows {
                WKNavigationResponsePolicy::Allow
            } else {
                WKNavigationResponsePolicy::Cancel
            },));
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        unsafe fn started(&self, view: &WKWebView, which: Option<&WKNavigation>) {
            self.ivars().begun.set(address_of(which));
            self.ivars().unshown.set(true);
            self.say(Event::Leaving(address(view)));
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        unsafe fn arrived(&self, view: &WKWebView, _: Option<&WKNavigation>) {
            self.ivars().unshown.set(false);
            self.here(view);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        unsafe fn finished(&self, _: &WKWebView, _: Option<&WKNavigation>) {
            self.say(Event::Loaded(Ok(())));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        unsafe fn not_begun(&self, _: &WKWebView, which: Option<&WKNavigation>, why: &NSError) {
            self.failed(which, why);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        unsafe fn broke_off(&self, _: &WKWebView, which: Option<&WKNavigation>, why: &NSError) {
            self.failed(which, why);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        unsafe fn crashed(&self, _: &WKWebView) {
            self.say(Event::Crashed);
        }
    }

    unsafe impl WKUIDelegate for Watcher {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        unsafe fn new_window(
            &self,
            _: &WKWebView,
            _: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            let url = unsafe { action.request() }.URL().and_then(|u| u.absoluteString());
            if let Some(url) = url {
                self.say(Event::NewWindow(url.to_string()));
            }
            None
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        unsafe fn may_record(
            &self,
            _: &WKWebView,
            _: &WKSecurityOrigin,
            _: &WKFrameInfo,
            _: WKMediaCaptureType,
            decide: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            decide.call((WKPermissionDecision::Deny,));
        }
    }
);

fn address_of(which: Option<&WKNavigation>) -> usize {
    which.map_or(0, |w| std::ptr::from_ref(w) as usize)
}

fn address(view: &WKWebView) -> String {
    let url = unsafe { view.URL() }.and_then(|u| u.absoluteString());
    url.map(|u| u.to_string()).unwrap_or_default()
}

/// What a failed load says. `None`: it was stopped, or became a download.
fn trouble(error: &NSError) -> Option<Trouble> {
    let (domain, code) = (error.domain().to_string(), error.code());
    if domain != "NSURLErrorDomain" {
        // "Frame load interrupted".
        return (domain != "WebKitErrorDomain" || code != 102).then_some(Trouble::Silent);
    }
    Some(match code {
        -999 => return None,
        -1206..=-1200 | -2000 => Trouble::Certificate,
        -1003 | -1006 => Trouble::NoSuchSite,
        -1009 | -1018 | -1020 => Trouble::Offline,
        -1001 => Trouble::Slow,
        _ => Trouble::Silent,
    })
}

impl Watcher {
    fn new(out: Sender<Event>) -> Retained<Self> {
        let this = Self::alloc(main_thread()).set_ivars(Watching {
            out,
            told: RefCell::default(),
            begun: Cell::new(0),
            unshown: Cell::new(false),
        });
        // SAFETY: `init` of NSObject.
        unsafe { msg_send![super(this), init] }
    }

    fn say(&self, event: Event) {
        let _ = self.ivars().out.try_send(event);
    }

    /// WebKit already gives the address of a page that is only being asked
    /// for, and takes it back when that fails.
    fn here(&self, view: &WKWebView) {
        if self.ivars().unshown.get() {
            return;
        }
        let now = unsafe { (address(view), view.canGoBack(), view.canGoForward()) };
        if !now.0.is_empty() && *self.ivars().told.borrow() != now {
            *self.ivars().told.borrow_mut() = now.clone();
            let (url, back, forward) = now;
            self.say(Event::Here { url, back, forward });
        }
    }

    fn failed(&self, which: Option<&WKNavigation>, why: &NSError) {
        // Another one took its place.
        if self.ivars().begun.get() != address_of(which) {
            return;
        }
        let why = trouble(why).map_or(Ok(()), |t| Err(t.text().to_owned()));
        self.say(Event::Loaded(why));
    }
}

// ----- the hole in GPUI's view

/// Where clicks belong to the page.
struct Hole {
    /// GPUI's view.
    over: usize,
    /// From the top left of the window.
    area: NSRect,
    above: Vec<NSRect>,
}

thread_local! {
    static HOLE: RefCell<Option<Hole>> = const { RefCell::new(None) };
}

fn holds(r: &NSRect, x: f64, y: f64) -> bool {
    x >= r.origin.x
        && y >= r.origin.y
        && x < r.origin.x + r.size.width
        && y < r.origin.y + r.size.height
}

/// `hitTest:` of GPUI's view: nothing is there where the page is seen.
extern "C-unwind" fn hit_test(this: &NSView, _: Sel, at: NSPoint) -> *mut NSView {
    // SAFETY: the superview is alive during a hit test; `at` is in its terms.
    let own = this.convertPoint_fromView(at, unsafe { this.superview() }.as_deref());
    let height = this.bounds().size.height;
    let y = if this.isFlipped() {
        own.y
    } else {
        height - own.y
    };
    let through = HOLE.with(|hole| {
        hole.borrow().as_ref().is_some_and(|h| {
            h.over == std::ptr::from_ref(this) as usize
                && holds(&h.area, own.x, y)
                && !h.above.iter().any(|a| holds(a, own.x, y))
        })
    });
    if through {
        return std::ptr::null_mut();
    }
    // SAFETY: NSView has this method, with these types.
    unsafe { msg_send![super(this, NSView::class()), hitTest: at] }
}

/// Gives GPUI's view what it lacks: a hole, and the pointer also while the
/// page has the keyboard (AppKit tells the first responder only).
fn prepare(gpui: &NSView) {
    type HitTest = extern "C-unwind" fn(&NSView, Sel, NSPoint) -> *mut NSView;
    let class: &AnyClass = gpui.class();
    let method: HitTest = hit_test;
    let types = NSView::class()
        .instance_method(sel!(hitTest:))
        .map(|m| unsafe { ffi::method_getTypeEncoding(m) });
    let Some(types) = types else { return };
    // SAFETY: the function has the type of the method it stands in for. A
    // second call changes nothing and says so.
    let new = unsafe {
        ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            sel!(hitTest:),
            std::mem::transmute::<HitTest, objc2::runtime::Imp>(method),
            types,
        )
    };
    if new.as_bool() {
        let options = NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveInKeyWindow
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the view owns the area and outlives it.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(gpui),
                None,
            )
        };
        gpui.addTrackingArea(&area);
    }
}

// ----- keys

/// GPUI's names of keys.
fn key_name(ev: &NSEvent) -> Option<String> {
    let typed = ev.charactersIgnoringModifiers()?.to_string();
    let c = typed.chars().next()?;
    Some(match c as u32 {
        0x1b => "escape".into(),
        0x20 => "space".into(),
        0x0d | 0x03 => "enter".into(),
        0x09 | 0x19 => "tab".into(),
        0x7f => "backspace".into(),
        0xf700 => "up".into(),
        0xf701 => "down".into(),
        0xf702 => "left".into(),
        0xf703 => "right".into(),
        n @ 0xf704..=0xf70f => format!("f{}", n - 0xf703),
        0xf728 => "delete".into(),
        0xf729 => "home".into(),
        0xf72b => "end".into(),
        0xf72c => "pageup".into(),
        0xf72d => "pagedown".into(),
        _ => c.to_lowercase().collect(),
    })
}

fn modifiers(ev: &NSEvent) -> Modifiers {
    let flags = ev.modifierFlags();
    Modifiers {
        control: flags.contains(NSEventModifierFlags::Control),
        alt: flags.contains(NSEventModifierFlags::Option),
        shift: flags.contains(NSEventModifierFlags::Shift),
        platform: flags.contains(NSEventModifierFlags::Command),
        function: false,
    }
}

/// Handles a key while the page has the keyboard. `false`: AppKit goes on.
fn pressed(view: &WebView, taken: &Taken, out: &Sender<Event>, ev: &NSEvent) -> bool {
    let first = view.window().and_then(|w| w.firstResponder());
    let ours = first.as_deref().is_some_and(|f| std::ptr::addr_eq(f, view));
    let window = ev.window(main_thread());
    if !ours || window.as_deref() != view.window().as_deref() {
        return false;
    }
    let Some(key) = key_name(ev) else {
        return false;
    };
    // An input method has these keys while it writes.
    let composing: bool = unsafe { msg_send![view, hasMarkedText] };
    if !composing {
        let press = KeyDownEvent {
            keystroke: Keystroke {
                modifiers: modifiers(ev),
                key: key.clone(),
                key_char: None,
            },
            is_held: ev.isARepeat(),
        };
        let combo = crate::app::format_keystroke(&press).unwrap_or_default();
        if taken.borrow().contains(&combo.to_lowercase()) {
            let _ = out.try_send(Event::Key(press.keystroke));
            return true;
        }
    }
    let held = modifiers(ev);
    if !held.platform {
        // AppKit would ask GPUI first about arrows and combinations.
        view.keyDown(ev);
        return true;
    }
    // An app without an Edit menu has to do this itself.
    let action = match (key.as_str(), held.shift) {
        ("c", false) => sel!(copy:),
        ("x", false) => sel!(cut:),
        ("v", false) => sel!(paste:),
        ("a", false) => sel!(selectAll:),
        ("z", false) => sel!(undo:),
        ("z", true) => sel!(redo:),
        _ => return false,
    };
    let app = NSApplication::sharedApplication(main_thread());
    // SAFETY: standard editing actions, sent to whatever has the focus.
    unsafe { app.sendAction_to_from(action, None, None) }
}

// ----- the page

pub struct WebPage {
    view: Retained<WebView>,
    watcher: Retained<Watcher>,
    /// GPUI's view.
    gpui: Retained<NSView>,
    keys: Option<Retained<AnyObject>>,
    place: Cell<NSRect>,
    shown: Cell<bool>,
    enabled: Cell<bool>,
    focused: Cell<bool>,
    hidden: bool,
}

impl Drop for WebPage {
    fn drop(&mut self) {
        if !self.hidden {
            HOLE.with(|h| *h.borrow_mut() = None);
        }
        self.leave();
        // SAFETY: what `new` added is taken away again.
        unsafe {
            if let Some(keys) = &self.keys {
                NSEvent::removeMonitor(keys);
            }
            for key in WATCHED {
                let key = NSString::from_str(key);
                self.view.removeObserver_forKeyPath(&self.watcher, &key);
            }
            self.view.setNavigationDelegate(None);
            self.view.setUIDelegate(None);
            // It would keep the watcher, and itself.
            let scripts = self.view.configuration().userContentController();
            scripts.removeAllUserScripts();
            scripts.removeScriptMessageHandlerForName(&NSString::from_str("ipc"));
            self.view.stopLoading();
        }
        self.view.removeFromSuperview();
    }
}

impl WebPage {
    pub fn new(
        parent: isize,
        _: PathBuf,
        taken: Taken,
        role: Role,
        out: Sender<Event>,
    ) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("not the main thread")?;
        // SAFETY: `parent` is GPUI's view, from `main_window` just now.
        let gpui = unsafe { Retained::retain(parent as *mut NSView) }.ok_or("no window")?;
        let content = unsafe { gpui.superview() }.ok_or("no window")?;
        prepare(&gpui);
        let hidden = matches!(role, Role::Hidden(_));
        let watcher = Watcher::new(out.clone());
        let frame = NSRect::new(NSPoint::new(FAR, 0.0), NSSize::new(1280.0, 853.0));
        // SAFETY: on the main thread, with values of the documented types.
        let view: Retained<WebView> = unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            // Some sites turn away what does not say it is Safari.
            config.setApplicationNameForUserAgent(Some(&NSString::from_str(
                "Version/18.5 Safari/605.1.15",
            )));
            let preferences = config.preferences();
            // macOS 14: a page nobody sees goes on with its work.
            if preferences.respondsToSelector(sel!(setInactiveSchedulingPolicy:)) {
                preferences.setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::None);
            }
            let scripts = config.userContentController();
            let handler = ProtocolObject::from_ref(&*watcher);
            scripts.addScriptMessageHandler_name(handler, &NSString::from_str("ipc"));
            let own = match role {
                Role::Shown(script) => format!("{}\n{script}", web::SCRIPT),
                Role::Hidden(script) => script,
            };
            for script in [IPC, own.as_str()] {
                scripts.addUserScript(
                    &WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                        mtm.alloc(),
                        &NSString::from_str(script),
                        WKUserScriptInjectionTime::AtDocumentStart,
                        false,
                    ),
                );
            }
            msg_send![WebView::alloc(mtm), initWithFrame: frame, configuration: &*config]
        };
        unsafe {
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*watcher)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*watcher)));
            for key in WATCHED {
                view.addObserver_forKeyPath_options_context(
                    &watcher,
                    &NSString::from_str(key),
                    NSKeyValueObservingOptions::empty(),
                    std::ptr::null_mut(),
                );
            }
        }
        content.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, Some(&gpui));
        let keys = if hidden {
            None
        } else {
            let of = WeakId::from_retained(&view);
            let monitor = RcBlock::new(move |ev: NonNull<NSEvent>| -> *mut NSEvent {
                // SAFETY: AppKit passes a valid event.
                let done = of
                    .load()
                    .is_some_and(|view| pressed(&view, &taken, &out, unsafe { ev.as_ref() }));
                if done {
                    std::ptr::null_mut()
                } else {
                    ev.as_ptr()
                }
            });
            // SAFETY: the block takes and gives what AppKit documents.
            unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    NSEventMask::KeyDown,
                    &monitor,
                )
            }
        };
        if !hidden {
            view.setHidden(true);
        }
        Ok(Self {
            view,
            watcher,
            gpui,
            keys,
            place: Cell::new(frame),
            shown: Cell::new(hidden),
            enabled: Cell::new(!hidden),
            focused: Cell::new(false),
            hidden,
        })
    }

    fn put(&self, frame: NSRect) {
        if self.place.replace(frame) != frame {
            self.view.setFrame(frame);
        }
    }

    /// Out of sight, but drawing: a hidden page stops its timers.
    pub fn park(&self, _: f32) {
        let mut frame = self.place.get();
        frame.origin.x = FAR;
        self.put(frame);
        self.no_hole();
        self.show(true);
    }

    fn no_hole(&self) {
        if !self.hidden {
            HOLE.with(|h| *h.borrow_mut() = None);
        }
    }

    pub fn load(&self, url: &str) {
        let Some(url) =
            NSURL::URLWithString(&NSString::from_str(url)).filter(|_| web::allowed(url))
        else {
            return;
        };
        unsafe { self.view.loadRequest(&NSURLRequest::requestWithURL(&url)) };
    }

    pub fn reload(&self) {
        unsafe { self.view.reload() };
    }

    pub fn stop(&self) {
        unsafe { self.view.stopLoading() };
    }

    pub fn back(&self) {
        unsafe { self.view.goBack() };
    }

    pub fn forward(&self) {
        unsafe { self.view.goForward() };
    }

    pub fn run(&self, script: &str) {
        let script = NSString::from_str(script);
        // SAFETY: nobody waits for the answer.
        unsafe {
            self.view
                .evaluateJavaScript_completionHandler(&script, None)
        };
    }

    /// How far the page is scrolled down.
    pub fn scrolled(&self) -> Receiver<f64> {
        let (send, answer) = async_channel::bounded(1);
        let done = RcBlock::new(move |y: *mut AnyObject, _: *mut NSError| {
            // SAFETY: WebKit passes a valid object or none.
            let y = unsafe { y.as_ref() }.and_then(|y| y.downcast_ref::<NSNumber>());
            let _ = send.try_send(y.map_or(0.0, |y| y.as_f64()));
        });
        let script = NSString::from_str("window.scrollY");
        // SAFETY: the block takes what WebKit passes.
        unsafe {
            self.view
                .evaluateJavaScript_completionHandler(&script, Some(&done))
        };
        answer
    }

    pub fn show(&self, on: bool) {
        if self.shown.replace(on) != on {
            self.view.setHidden(!on);
        }
        if !on {
            self.no_hole();
        }
    }

    /// Whether clicks go to the page at all: not while a menu is open.
    pub fn enable(&self, on: bool) {
        self.enabled.set(on);
        if !on {
            self.no_hole();
        }
    }

    pub fn focus(&self) {
        self.focused.set(true);
        if let Some(window) = self.view.window() {
            window.makeFirstResponder(Some(&self.view));
        }
    }

    /// Gives the keyboard back to 夜读.
    pub fn leave(&self) {
        self.focused.set(false);
        if let Some(window) = self.gpui.window() {
            window.makeFirstResponder(Some(&self.gpui));
        }
    }

    /// Presses a key in the page, by its DOM name.
    pub fn press(&self, key: &str) {
        let (typed, code) = match key {
            " " => (' ', 49),
            "PageUp" => ('\u{f72c}', 116),
            "PageDown" => ('\u{f72d}', 121),
            "End" => ('\u{f72b}', 119),
            "Home" => ('\u{f729}', 115),
            "ArrowLeft" => ('\u{f702}', 123),
            "ArrowUp" => ('\u{f700}', 126),
            "ArrowRight" => ('\u{f703}', 124),
            "ArrowDown" => ('\u{f701}', 125),
            _ => return,
        };
        let text = NSString::from_str(&typed.to_string());
        let number = self.view.window().map_or(0, |w| w.windowNumber());
        for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
            let ev = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                NSPoint::ZERO,
                NSEventModifierFlags::empty(),
                NSProcessInfo::processInfo().systemUptime(),
                number,
                None,
                &text,
                &text,
                false,
                code,
            );
            match ev {
                Some(ev) if kind == NSEventType::KeyDown => self.view.keyDown(&ev),
                Some(ev) => self.view.keyUp(&ev),
                None => {}
            }
        }
    }

    pub fn moved(&self) {}

    /// Where the page is, and the parts of it that belong to something above it.
    pub fn place(&self, area: Bounds<Pixels>, _: f32, above: &[(Bounds<Pixels>, f32)]) {
        let rect = |b: &Bounds<Pixels>| {
            NSRect::new(
                NSPoint::new(f32::from(b.left()).into(), f32::from(b.top()).into()),
                NSSize::new(
                    f32::from(b.size.width).max(1.0).into(),
                    f32::from(b.size.height).max(1.0).into(),
                ),
            )
        };
        let area = rect(&area);
        let mut frame = area;
        // AppKit counts from the bottom.
        // SAFETY: the superview is alive while the view is.
        let whole = unsafe { self.view.superview() }.map(|v| (v.bounds(), v.isFlipped()));
        if let Some((whole, false)) = whole {
            frame.origin.y = whole.size.height - area.origin.y - area.size.height;
        }
        self.put(frame);
        let hole = self.enabled.get().then(|| Hole {
            over: Retained::as_ptr(&self.gpui) as usize,
            area,
            above: above.iter().map(|(b, _)| rect(b)).collect(),
        });
        HOLE.with(|h| *h.borrow_mut() = hole);
        // A click on 夜读's bar took the keyboard along.
        if self.focused.get()
            && let Some(window) = self.gpui.window().filter(|w| w.isKeyWindow())
            && let Some(first) = window.firstResponder()
            && std::ptr::addr_eq(&*first, &*self.gpui)
        {
            window.makeFirstResponder(Some(&self.view));
        }
    }

    /// WebKit draws the page, and chooses the pointer over it.
    pub fn paint(
        &self,
        _: Bounds<Pixels>,
        hitbox: &Hitbox,
        _: &FocusHandle,
        window: &mut Window,
        _: &mut App,
    ) {
        if self.enabled.get() {
            window.keep_cursor(hitbox);
        }
    }

    /// The visible page.
    pub fn capture(&self) -> Receiver<Result<Photo, String>> {
        let (send, answer) = async_channel::bounded(1);
        let done = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
            // SAFETY: WebKit passes valid objects or none.
            let (image, error) = unsafe { (image.as_ref(), error.as_ref()) };
            let taken = image.and_then(|i| i.TIFFRepresentation());
            let _ = send.try_send(match taken {
                Some(tiff) => Ok(Photo::Tiff(tiff.to_vec())),
                None => Err(error.map_or_else(
                    || "the page could not be pictured".to_owned(),
                    |e| e.localizedDescription().to_string(),
                )),
            });
        });
        // SAFETY: a block of the documented type.
        unsafe {
            self.view
                .takeSnapshotWithConfiguration_completionHandler(None, &done);
        }
        answer
    }

    /// Deletes everything a site keeps here, cookies of its whole domain included.
    pub fn clear_site(&self, origins: &[&str]) {
        let hosts: Vec<String> = origins
            .iter()
            .filter_map(|o| web::host(o))
            .map(str::to_owned)
            .collect();
        // WebKit names what it keeps by registrable domains.
        clear(move |name| {
            hosts
                .iter()
                .any(|h| h == name || h.ends_with(&format!(".{name}")))
        });
    }

    pub fn clear_all(&self) {
        clear_closed(Path::new(""));
    }
}

/// The page reaches 夜读 by the same name everywhere.
const IPC: &str = "Object.defineProperty(window,'ipc',{value:Object.freeze({postMessage:\
    s=>window.webkit.messageHandlers.ipc.postMessage(s)})});";

fn clear(which: impl Fn(&str) -> bool + 'static) {
    let mtm = main_thread();
    // SAFETY: on the main thread, with blocks of the documented types.
    unsafe {
        let store = WKWebsiteDataStore::defaultDataStore(mtm);
        let all = WKWebsiteDataStore::allWebsiteDataTypes(mtm);
        let (from, kinds) = (store.clone(), all.clone());
        let found = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
            let records = records.as_ref().to_vec();
            let theirs: Vec<_> = records
                .into_iter()
                .filter(|r| which(&r.displayName().to_string()))
                .collect();
            let nothing = RcBlock::new(|| {});
            from.removeDataOfTypes_forDataRecords_completionHandler(
                &kinds,
                &NSArray::from_retained_slice(&theirs),
                &nothing,
            );
        });
        store.fetchDataRecordsOfTypes_completionHandler(&all, &found);
    }
}

/// Everything websites left here, while no page is open.
pub fn clear_closed(_: &Path) {
    clear(|name| !name.contains(JJWXC));
}

/// Makes the picture of a page smaller, away from the main thread.
pub fn jpeg(tiff: &[u8]) -> Option<Vec<u8>> {
    let bitmap =
        NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &NSData::with_bytes(tiff))?;
    // SAFETY: no properties, so none of a wrong type.
    let jpeg = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::JPEG, &NSDictionary::new())
    }?;
    Some(jpeg.to_vec())
}

/// GPUI's view.
pub fn main_window(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::AppKit(w) => Some(w.ns_view.as_ptr() as isize),
        _ => None,
    }
}
