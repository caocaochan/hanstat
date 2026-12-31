//! What the page helper ([`super::web`]) does on macOS beyond wry.
//!
//! - Cookies: wry's `cookies_for_url` compares whole host names, so cookies
//!   for `.jjwxc.net`, which hold the sign-in, never match m./my./www. Its
//!   calls also run the main loop inside a winit event handler, where winit
//!   panics if another event comes in. Here WebKit's cookie store answers in
//!   its own time.
//! - The window: macOS may refuse to activate a background process, which
//!   would leave the window behind 夜读's.
//! - ⌘C, ⌘V and the like reach a page only through an Edit menu.

use super::web::{Site, cookie_reaches, emit};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{NSApplication, NSAutoresizingMaskOptions, NSMenu, NSMenuItem};
use objc2_foundation::{
    NSArray, NSDate, NSHTTPCookie, NSHTTPCookieDomain, NSHTTPCookieExpires, NSHTTPCookieName,
    NSHTTPCookiePath, NSHTTPCookieValue, NSMutableDictionary, NSString,
};
use objc2_web_kit::WKHTTPCookieStore;
use serde_json::json;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::ptr::NonNull;
use std::rc::Rc;
use wry::{WebView, WebViewExtMacOS};

/// Let the page fill its window at every size.
pub(super) fn fill_window(wv: &WebView) {
    wv.webview().setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
}

/// Bring the window above the other apps' windows, active or not.
pub(super) fn bring_to_front(wv: &WebView) {
    wv.ns_window().orderFrontRegardless();
}

/// Add Edit to the menu bar winit made.
pub(super) fn add_edit_menu() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(bar) = NSApplication::sharedApplication(mtm).mainMenu() else {
        return;
    };
    let menu = NSMenu::initWithTitle(mtm.alloc(), &NSString::from_str("Edit"));
    for (title, action, key) in [
        ("Undo", sel!(undo:), "z"),
        ("Redo", sel!(redo:), "Z"),
        ("Cut", sel!(cut:), "x"),
        ("Copy", sel!(copy:), "c"),
        ("Paste", sel!(paste:), "v"),
        ("Select All", sel!(selectAll:), "a"),
    ] {
        // SAFETY: standard editing actions, sent to whatever has the focus.
        unsafe {
            menu.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(key),
            );
        }
    }
    let item = NSMenuItem::new(mtm);
    item.setSubmenu(Some(&menu));
    bar.addItem(&item);
}

fn store(wv: &WebView) -> Retained<WKHTTPCookieStore> {
    // SAFETY: on the main thread, as every use of a WebView is.
    unsafe {
        wv.webview()
            .configuration()
            .websiteDataStore()
            .httpCookieStore()
    }
}

/// Hand every cookie in the jar to `then`.
fn all_cookies(store: &WKHTTPCookieStore, then: impl Fn(Vec<Retained<NSHTTPCookie>>) + 'static) {
    let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
        // SAFETY: WebKit passes a valid array for the length of the call.
        then(unsafe { cookies.as_ref() }.to_vec());
    });
    // SAFETY: the block takes what WebKit passes.
    unsafe { store.getAllCookies(&block) };
}

/// Answer the `cookies` command.
pub(super) fn cookies(wv: &WebView, site: Site) {
    all_cookies(&store(wv), move |jar| {
        let mut out = BTreeMap::new();
        for host in site.hosts().iter().rev() {
            for c in &jar {
                if cookie_reaches(&c.domain().to_string(), host) {
                    out.insert(c.name().to_string(), c.value().to_string());
                }
            }
        }
        emit(&json!({ "ev": "cookies", "cookies": out }));
    });
}

/// A block that emits `reply` once it has been called `times` times.
fn after(times: usize, reply: serde_json::Value) -> RcBlock<dyn Fn()> {
    let left = Rc::new(Cell::new(times));
    RcBlock::new(move || {
        left.set(left.get().saturating_sub(1));
        if left.get() == 0 {
            emit(&reply);
        }
    })
}

/// Answer the `set_cookies` command.
pub(super) fn set_cookies(wv: &WebView, site: Site, cookies: BTreeMap<String, String>) {
    // The expiry only bounds the local copy; the site decides whether the
    // session holds.
    let expires = NSDate::dateWithTimeIntervalSinceNow(180.0 * 86_400.0);
    let domain = NSString::from_str(site.cookie_domain());
    let path = NSString::from_str("/");
    let (mut made, mut failed) = (Vec::new(), Vec::new());
    for (name, value) in cookies {
        let (n, v) = (NSString::from_str(&name), NSString::from_str(&value));
        // SAFETY: each property has the type NSHTTPCookie documents for it.
        let cookie = unsafe {
            let values: [&AnyObject; 5] = [&n, &v, &domain, &path, &expires];
            let properties = NSMutableDictionary::from_slices(
                &[
                    NSHTTPCookieName,
                    NSHTTPCookieValue,
                    NSHTTPCookieDomain,
                    NSHTTPCookiePath,
                    NSHTTPCookieExpires,
                ],
                &values,
            );
            NSHTTPCookie::cookieWithProperties(&properties)
        };
        match cookie {
            Some(c) => made.push(c),
            None => failed.push(name),
        }
    }
    let reply = if failed.is_empty() {
        json!({ "ev": "done" })
    } else {
        json!({ "ev": "done", "error": failed.join(", ") })
    };
    if made.is_empty() {
        emit(&reply);
        return;
    }
    let (store, done) = (store(wv), after(made.len(), reply));
    for c in &made {
        // SAFETY: a valid cookie and a block of the documented type.
        unsafe { store.setCookie_completionHandler(c, Some(&done)) };
    }
}

/// Answer the `clear_cookies` command.
pub(super) fn clear_cookies(wv: &WebView, site: Site) {
    let jar = store(wv);
    let from = jar.clone();
    all_cookies(&jar, move |cookies| {
        let ours: Vec<_> = cookies
            .iter()
            .filter(|c| {
                let domain = c.domain().to_string();
                site.hosts().iter().any(|h| cookie_reaches(&domain, h))
            })
            .collect();
        let reply = json!({ "ev": "done" });
        if ours.is_empty() {
            emit(&reply);
            return;
        }
        let done = after(ours.len(), reply);
        for c in ours {
            // SAFETY: a cookie from this jar and a block of the documented type.
            unsafe { from.deleteCookie_completionHandler(c, Some(&done)) };
        }
    });
}
