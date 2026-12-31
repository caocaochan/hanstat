//! The page helper on Linux: a hidden GTK 4 window holding a WebKitGTK 6.0
//! WebView, speaking the same protocol as the wry helper in [`super::web`].
//! wry isn't used here: on Linux it needs WebKitGTK 4.1 (GTK 3), which GNOME
//! dropped from its Flatpak runtime after GNOME 51.
//!
//! What differs from the wry helper:
//! - Alerts and confirms come through WebKit's `script-dialog` signal, so the
//!   page's own `alert`/`confirm` stay untouched.
//! - Only top-level pages are kept to JJWXC, as WebView2 and WKWebView do:
//!   WebKitGTK's navigation decisions don't say which frame they're for, so
//!   the check is on the main frame's response. Frames (captchas) load freely.
//! - The cookie jar is an SQLite file in the profile folder.

use super::web::{Cmd, Site, emit};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use webkit6::prelude::*;
use webkit6::{gtk, soup};

/// The app id, so the window gets the app's name and icon on Wayland.
const APP_ID: &str = "io.github.caocaochan.hanstat";

struct Helper {
    site: Site,
    window: gtk::Window,
    view: webkit6::WebView,
    cookies: webkit6::CookieManager,
}

/// What to do with a top-level page at `uri`.
enum Verdict {
    Allow,
    /// An http:// allowed page: load it again over https.
    Upgrade(String),
    Block,
}

fn verdict(site: Site, uri: &str) -> Verdict {
    if uri == "about:blank" {
        return Verdict::Allow;
    }
    match site.allowed_host(uri) {
        Some((true, _)) => Verdict::Allow,
        Some((false, _)) => Verdict::Upgrade(uri.replacen("http://", "https://", 1)),
        None => Verdict::Block,
    }
}

impl Helper {
    fn new(site: Site, data_dir: &Path) -> Result<Helper, String> {
        let data = data_dir.to_string_lossy();
        let cache = data_dir.join("cache");
        let session =
            webkit6::NetworkSession::new(Some(data.as_ref()), Some(&cache.to_string_lossy()));
        let cookies = session
            .cookie_manager()
            .ok_or("WebKit gave no cookie manager")?;
        cookies.set_persistent_storage(
            &data_dir.join("cookies.sqlite").to_string_lossy(),
            webkit6::CookiePersistentStorage::Sqlite,
        );
        let ucm = webkit6::UserContentManager::new();
        if site == Site::Gongzicp {
            let script = webkit6::UserScript::new(
                super::web::GONGZICP_XHR_HOOK_JS,
                webkit6::UserContentInjectedFrames::AllFrames,
                webkit6::UserScriptInjectionTime::Start,
                &[],
                &[],
            );
            ucm.add_script(&script);
        }
        let view = webkit6::WebView::builder()
            .network_session(&session)
            .user_content_manager(&ucm)
            .build();
        view.connect_decide_policy(move |view, decision, kind| match kind {
            webkit6::PolicyDecisionType::NewWindowAction => {
                decision.ignore();
                true
            }
            // A top-level http:// allowed link is upgraded before it's
            // requested. Other hosts can't be told apart from frames here,
            // so they're stopped at their response instead.
            webkit6::PolicyDecisionType::NavigationAction => {
                let uri = decision
                    .downcast_ref::<webkit6::NavigationPolicyDecision>()
                    .and_then(|d| d.navigation_action())
                    .and_then(|a| a.request())
                    .and_then(|r| r.uri());
                match uri.as_deref().map(|u| verdict(site, u)) {
                    Some(Verdict::Upgrade(https)) => {
                        decision.ignore();
                        let view = view.clone();
                        gtk::glib::idle_add_local_once(move || view.load_uri(&https));
                        true
                    }
                    _ => false,
                }
            }
            webkit6::PolicyDecisionType::Response => {
                let Some(d) = decision.downcast_ref::<webkit6::ResponsePolicyDecision>() else {
                    return false;
                };
                if !d.is_main_frame_main_resource() {
                    return false;
                }
                let uri = d
                    .response()
                    .and_then(|r| r.uri())
                    .or_else(|| d.request().and_then(|r| r.uri()));
                match uri.as_deref().map(|u| verdict(site, u)) {
                    Some(Verdict::Allow) => false,
                    Some(Verdict::Upgrade(https)) => {
                        decision.ignore();
                        let view = view.clone();
                        gtk::glib::idle_add_local_once(move || view.load_uri(&https));
                        true
                    }
                    Some(Verdict::Block) | None => {
                        decision.ignore();
                        true
                    }
                }
            }
            _ => false,
        });
        view.connect_create(|_, _| None);
        view.connect_script_dialog(|_, dialog| match dialog.dialog_type() {
            webkit6::ScriptDialogType::Alert | webkit6::ScriptDialogType::Confirm => {
                let message = dialog.message().unwrap_or_default();
                emit(&json!({ "ev": "alert", "message": message.as_str() }));
                if dialog.dialog_type() == webkit6::ScriptDialogType::Confirm {
                    dialog.confirm_set_confirmed(true);
                }
                true
            }
            _ => false,
        });
        let (w, h) = site.default_size();
        let window = gtk::Window::builder()
            .title(site.title())
            .default_width(w as i32)
            .default_height(h as i32)
            .child(&view)
            .build();
        window.connect_close_request(|w| {
            w.set_visible(false);
            emit(&json!({ "ev": "closed" }));
            gtk::glib::Propagation::Stop
        });
        view.load_uri("about:blank");
        Ok(Helper {
            site,
            window,
            view,
            cookies,
        })
    }

    fn user_agent(&self) -> String {
        WebViewExt::settings(&self.view)
            .and_then(|s| s.user_agent())
            .map(|ua| ua.to_string())
            .unwrap_or_default()
    }

    async fn cookies(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for host in self.site.hosts().iter().rev() {
            for mut c in self.cookies.cookies_future(host).await.unwrap_or_default() {
                if let (Some(name), Some(value)) = (c.name(), c.value()) {
                    out.insert(name.to_string(), value.to_string());
                }
            }
        }
        out
    }

    /// Run one command; `false` to stop.
    async fn run(&self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Load { url } => self.view.load_uri(&url),
            Cmd::Eval { id, js } => {
                // Not awaited: a slow script mustn't hold up the next command.
                let view = self.view.clone();
                gtk::glib::spawn_future_local(async move {
                    let value = match view.evaluate_javascript_future(&js, None, None).await {
                        // The result serialised as JSON, as wry gives it.
                        Ok(v) => Value::String(
                            v.to_json(0)
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| "null".into()),
                        ),
                        Err(_) => Value::Null,
                    };
                    emit(&json!({ "ev": "eval", "id": id, "value": value }));
                });
            }
            Cmd::Show { title } => {
                self.window.set_title(Some(&title));
                self.window.present();
                self.view.grab_focus();
                emit(&json!({ "ev": "shown", "visible": self.window.is_visible() }));
            }
            Cmd::Hide => self.window.set_visible(false),
            Cmd::Cookies => {
                let cookies = self.cookies().await;
                emit(&json!({ "ev": "cookies", "cookies": cookies }));
            }
            Cmd::SetCookies { cookies } => {
                let domain = self.site.cookie_domain();
                for (name, value) in cookies {
                    let c = soup::Cookie::new(&name, &value, domain, "/", 180 * 86_400);
                    let _ = self.cookies.add_cookie_future(&c).await;
                }
                emit(&json!({ "ev": "done" }));
            }
            Cmd::ClearCookies => {
                for host in self.site.hosts() {
                    for c in self.cookies.cookies_future(host).await.unwrap_or_default() {
                        let _ = self.cookies.delete_cookie_future(&c).await;
                    }
                }
                emit(&json!({ "ev": "done" }));
            }
            Cmd::Quit => return false,
        }
        true
    }
}

/// Run under a UTF-8 locale. When the user's locale isn't in the Flatpak
/// runtime, glibc falls back to "C" (ASCII), and WebKit's sandboxed launch
/// through flatpak-spawn then fails on any non-ASCII argument ("Invalid byte
/// sequence in conversion input"): the web process never starts and no page
/// loads. C.UTF-8 is built into glibc, so it is always there.
fn ensure_utf8_locale() {
    // SAFETY: the helper's first step, before any other thread exists; the
    // pointers are glibc's own, read before the next setlocale call.
    unsafe {
        let supported = !libc::setlocale(libc::LC_ALL, c"".as_ptr()).is_null()
            && std::ffi::CStr::from_ptr(libc::nl_langinfo(libc::CODESET)).to_bytes() == b"UTF-8";
        if !supported {
            std::env::set_var("LC_ALL", "C.UTF-8");
            libc::setlocale(libc::LC_ALL, c"C.UTF-8".as_ptr());
        }
    }
}

/// On NVIDIA's own driver, WebKit's DMA-BUF renderer can't make its buffers
/// ("Failed to create GBM buffer … Permission denied" in a Flatpak) and the
/// window stays blank. Debian and Gentoo patch WebKit to leave that renderer
/// on NVIDIA; the GNOME runtime's WebKit didn't, so ask for it here. Only the
/// captcha window is drawn, so the older renderer costs nothing that matters.
/// A user's own WEBKIT_* choice wins.
fn avoid_nvidia_dmabuf() {
    let nvidia = Path::new("/proc/driver/nvidia/version").exists()
        || Path::new("/sys/module/nvidia").exists();
    if nvidia
        && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
        && std::env::var_os("WEBKIT_FORCE_DMABUF_RENDERER").is_none()
    {
        // SAFETY: as in ensure_utf8_locale, before any other thread.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
}

/// Before anything of GTK or WebKit, and before any other thread.
pub(crate) fn prepare() {
    ensure_utf8_locale();
    avoid_nvidia_dmabuf();
    gtk::glib::set_prgname(Some(APP_ID));
}

/// The helper process's `main` (JJWXC default).
pub fn run_helper(data_dir: PathBuf) -> std::process::ExitCode {
    run_helper_for(Site::Jjwxc, data_dir)
}

/// The helper process's `main` for a specific [`Site`].
pub fn run_helper_for(site: Site, data_dir: PathBuf) -> std::process::ExitCode {
    prepare();
    let _ = std::fs::create_dir_all(&data_dir);
    if let Err(e) = gtk::init() {
        emit(&json!({ "ev": "failed", "error": e.to_string() }));
        return std::process::ExitCode::FAILURE;
    }
    let helper = match Helper::new(site, &data_dir) {
        Ok(h) => h,
        Err(e) => {
            emit(&json!({ "ev": "failed", "error": e }));
            return std::process::ExitCode::FAILURE;
        }
    };
    let (tx, rx) = async_channel::unbounded::<Cmd>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str::<Cmd>(&line) {
                Ok(Cmd::Quit) => break,
                Ok(c) => {
                    if tx.send_blocking(c).is_err() {
                        return;
                    }
                }
                Err(_) => {}
            }
        }
        // Dropping `tx` closes the channel, which ends the loop below.
    });
    let main_loop = gtk::glib::MainLoop::new(None, false);
    let stop = main_loop.clone();
    gtk::glib::spawn_future_local(async move {
        emit(&json!({ "ev": "ready", "ua": helper.user_agent() }));
        while let Ok(cmd) = rx.recv().await {
            if !helper.run(cmd).await {
                break;
            }
        }
        stop.quit();
    });
    main_loop.run();
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdicts() {
        assert!(matches!(
            verdict(Site::Jjwxc, "about:blank"),
            Verdict::Allow
        ));
        assert!(matches!(
            verdict(Site::Jjwxc, "https://m.jjwxc.net/book2/1"),
            Verdict::Allow
        ));
        match verdict(Site::Jjwxc, "http://my.jjwxc.net/login") {
            Verdict::Upgrade(u) => assert_eq!(u, "https://my.jjwxc.net/login"),
            _ => panic!("not upgraded"),
        }
        assert!(matches!(
            verdict(Site::Jjwxc, "https://example.com/"),
            Verdict::Block
        ));
        assert!(matches!(
            verdict(Site::Jjwxc, "file:///etc/passwd"),
            Verdict::Block
        ));
        assert!(matches!(
            verdict(
                Site::Gongzicp,
                "https://open.weixin.qq.com/connect/qrconnect"
            ),
            Verdict::Allow
        ));
    }
}
