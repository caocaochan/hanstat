//! The WebView JJWXC's pages run in: sign-in (Shumei device checks, signed
//! requests, captchas) and VIP chapters (decrypted by the page's scripts)
//! need JJWXC's own JavaScript. GPUI owns this process's event loop, so
//! the WebView lives in a helper process, this same exe started with
//! `--jjwxc-web <profile folder>`: a hidden window holding a WebView, shown
//! only when JJWXC asks for something the app can't do natively. On Windows
//! and macOS that's a winit window with a wry WebView (WebView2, WKWebView);
//! on Linux a GTK window with WebKitGTK 6.0 ([`super::web_gtk`]). Its cookie
//! jar persists in the profile folder.
//!
//! Protocol: one JSON object per line. The app sends commands on stdin
//! (`{"op":"load","url":…}`, `eval`, `show`, `hide`, `cookies`,
//! `set_cookies`, `clear_cookies`, `quit`); the helper answers on stdout
//! (`{"ev":"ready","ua":…}`, `eval`, `cookies`, `alert`, `shown`, `closed`). Stdin
//! closing (the app gone) ends it.

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
#[cfg(not(target_os = "linux"))]
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

pub const ARG: &str = "--jjwxc-web";
pub const GONGZICP_ARG: &str = "--gongzicp-web";
pub(super) const HOSTS: [&str; 3] = [
    "https://m.jjwxc.net/",
    "https://my.jjwxc.net/",
    "https://www.jjwxc.net/",
];
pub(super) const GONGZICP_HOSTS: [&str; 3] = [
    "https://www.gongzicp.com/",
    "https://m.gongzicp.com/",
    "https://webapi.gongzicp.com/",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    Jjwxc,
    Gongzicp,
}

impl Site {
    pub fn arg(self) -> &'static str {
        match self {
            Site::Jjwxc => ARG,
            Site::Gongzicp => GONGZICP_ARG,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Site::Jjwxc => "JJWXC",
            Site::Gongzicp => "Gongzicp",
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Site::Jjwxc => "JJWXC · 夜读",
            Site::Gongzicp => "长佩文学 · 夜读",
        }
    }

    pub(super) fn default_size(self) -> (f64, f64) {
        match self {
            Site::Jjwxc => (440.0, 820.0),
            Site::Gongzicp => (960.0, 760.0),
        }
    }

    pub(super) fn hosts(self) -> &'static [&'static str] {
        match self {
            Site::Jjwxc => &HOSTS,
            Site::Gongzicp => &GONGZICP_HOSTS,
        }
    }

    pub(super) fn cookie_domain(self) -> &'static str {
        match self {
            Site::Jjwxc => ".jjwxc.net",
            Site::Gongzicp => ".gongzicp.com",
        }
    }

    pub(super) fn allowed_host(self, url: &str) -> Option<(bool, &str)> {
        match self {
            Site::Jjwxc => jjwxc_host(url),
            Site::Gongzicp => gongzicp_host(url),
        }
    }
}

/// Gongzicp XHR observer injected at document start on all desktop platforms.
#[allow(dead_code)]
pub(super) const GONGZICP_XHR_HOOK_JS: &str = r#"(() => {
  try {
    if (location.host && location.host.endsWith('gongzicp.com') && !window.__yeduCpXhrHooked) {
      window.__yeduCpXhrHooked = true;
      const origOpen = XMLHttpRequest.prototype.open;
      const origSend = XMLHttpRequest.prototype.send;
      XMLHttpRequest.prototype.open = function(method, url) {
        this.__yeduUrl = String(url || '');
        return origOpen.apply(this, arguments);
      };
      XMLHttpRequest.prototype.send = function() {
        const u = this.__yeduUrl || '';
        if (u.includes('/novel/readCheck') || u.includes('/novel/chapterGetInfo')) {
          this.addEventListener('load', function() {
            try {
              const txt = this.responseText || '';
              if (u.includes('/novel/readCheck')) {
                const j = JSON.parse(txt);
                if (j && j.code === 200) {
                  sessionStorage.setItem('__yedu_cp_check_ok', String(Date.now()));
                }
              } else if (u.includes('/novel/chapterGetInfo')) {
                const j = JSON.parse(txt);
                const content = j && j.data && j.data.chapterInfo && j.data.chapterInfo.content;
                if (j && j.code === 200 && typeof content === 'string' && content.length > 40) {
                  sessionStorage.setItem('__yedu_cp_last_url', u);
                  sessionStorage.setItem('__yedu_cp_last_ch', txt);
                }
              }
            } catch (e) {}
          });
        }
        return origSend.apply(this, arguments);
      };
    }
  } catch (e) {}
})();"#;

/// Alerts and confirms reach the app instead of blocking a hidden window.
/// On Gongzicp pages, also record `/novel/readCheck` success and non-empty
/// `/novel/chapterGetInfo` payloads in `sessionStorage` so captcha completion
/// is detected from real server responses rather than DOM heuristics.
#[cfg(not(target_os = "linux"))]
const HOOKS: &str = r#"(() => {
  const send = (m) => { try { window.ipc.postMessage(JSON.stringify({ alert: String(m) })); } catch (e) {} };
  window.alert = (m) => send(m);
  window.confirm = (m) => { send(m); return true; };
})();"#;

/// The Domain to give wry for a cookie on `domain` and its subdomains.
/// wry passes `Cookie::domain()` on to WebView2's `CreateCookie`, and the `cookie` crate's getter drops one leading dot:
/// `.jjwxc.net` reached WebView2 as `jjwxc.net`, a host-only cookie that
/// m./my./www.jjwxc.net never see (WebView2 keeps `.jjwxc.net` and
/// `jjwxc.net` apart). With two dots, one survives.
#[cfg(windows)]
fn wry_domain(domain: &str) -> String {
    format!("..{}", domain.trim_start_matches('.'))
}

// ---------------------------------------------------------------- helper side

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum Cmd {
    Load { url: String },
    Eval { id: u64, js: String },
    Show { title: String },
    Hide,
    Cookies,
    SetCookies { cookies: BTreeMap<String, String> },
    ClearCookies,
    Quit,
}

#[cfg(not(target_os = "linux"))]
enum UserEvent {
    Cmd(Cmd),
    /// An http:// JJWXC page, loaded again over https.
    Upgrade(String),
    /// A page finished loading.
    Loaded,
    /// A page off JJWXC opened at the top level.
    #[cfg(target_os = "macos")]
    Strayed,
    Quit,
}

pub(super) fn emit(v: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

pub(super) fn jjwxc_host(url: &str) -> Option<(bool, &str)> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else {
        (false, url.strip_prefix("http://")?)
    };
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.split(':').next()?;
    let ok = host == "jjwxc.net"
        || host.ends_with(".jjwxc.net")
        || host == "jjwxc.org"
        || host.ends_with(".jjwxc.org");
    ok.then_some((https, host))
}

pub(super) fn gongzicp_host(url: &str) -> Option<(bool, &str)> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else {
        (false, url.strip_prefix("http://")?)
    };
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.split(':').next()?;
    let ok = host == "gongzicp.com"
        || host.ends_with(".gongzicp.com")
        || host == "weixin.qq.com"
        || host.ends_with(".weixin.qq.com")
        || host == "wx.qq.com"
        || host.ends_with(".wx.qq.com")
        || host == "graph.qq.com"
        || host.ends_with(".ptlogin2.qq.com")
        || host == "api.weibo.com";
    ok.then_some((https, host))
}

/// Whether a cookie for `domain` is sent to `host` (one of [`HOSTS`]): a
/// leading dot covers the subdomains, no dot means that host alone.
#[cfg(any(target_os = "macos", test))]
pub(super) fn cookie_reaches(domain: &str, host: &str) -> bool {
    let host = host.trim_start_matches("https://").trim_end_matches('/');
    match domain.strip_prefix('.') {
        Some(d) => host
            .strip_suffix(d)
            .is_some_and(|sub| sub.is_empty() || sub.ends_with('.')),
        None => domain == host,
    }
}

#[cfg(not(target_os = "linux"))]
struct Helper {
    site: Site,
    data_dir: PathBuf,
    proxy: winit::event_loop::EventLoopProxy<UserEvent>,
    window: Option<winit::window::Window>,
    webview: Option<wry::WebView>,
    context: Option<wry::WebContext>,
    /// `ready` was sent.
    ready: bool,
}

#[cfg(not(target_os = "linux"))]
impl Helper {
    fn start(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) -> Result<(), String> {
        let (w, h) = self.site.default_size();
        let site = self.site;
        let attrs = winit::window::Window::default_attributes()
            .with_title(site.title())
            .with_inner_size(winit::dpi::LogicalSize::new(w, h))
            .with_visible(false);
        let window = event_loop.create_window(attrs).map_err(|e| e.to_string())?;
        let context = self
            .context
            .insert(wry::WebContext::new(Some(self.data_dir.clone())));
        let upgrade = self.proxy.clone();
        let loaded = self.proxy.clone();
        let builder = wry::WebViewBuilder::new_with_web_context(context)
            .with_url("about:blank")
            // The hidden window must not take the focus from 夜读.
            .with_focused(false)
            .with_initialization_script(HOOKS)
            .with_initialization_script(if site == Site::Gongzicp {
                GONGZICP_XHR_HOOK_JS
            } else {
                ""
            })
            .with_background_throttling(wry::BackgroundThrottlingPolicy::Disabled)
            .with_ipc_handler(|req| {
                if let Ok(v) = serde_json::from_str::<Value>(req.body())
                    && let Some(m) = v.get("alert").and_then(Value::as_str)
                {
                    emit(&json!({ "ev": "alert", "message": m }));
                }
            })
            .with_navigation_handler(move |url| {
                if url == "about:blank" {
                    return true;
                }
                match site.allowed_host(&url) {
                    Some((true, _)) => true,
                    Some((false, _)) => {
                        let https = url.replacen("http://", "https://", 1);
                        let _ = upgrade.send_event(UserEvent::Upgrade(https));
                        false
                    }
                    // WKWebView asks about frames too, without saying so.
                    // Captchas load in frames, so there a top-level page is
                    // stopped when it opens instead (`Strayed`).
                    None => {
                        cfg!(target_os = "macos")
                            && ["https:", "about:", "blob:", "data:"]
                                .iter()
                                .any(|s| url.starts_with(s))
                    }
                }
            })
            .with_on_page_load_handler(move |event, _url| match event {
                wry::PageLoadEvent::Finished => {
                    let _ = loaded.send_event(UserEvent::Loaded);
                }
                #[cfg(target_os = "macos")]
                wry::PageLoadEvent::Started
                    if !_url.is_empty()
                        && _url != "about:blank"
                        && site.allowed_host(&_url).is_none() =>
                {
                    let _ = loaded.send_event(UserEvent::Strayed);
                }
                wry::PageLoadEvent::Started => {}
            })
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny);
        // On macOS `build` would replace the window's content view, which
        // winit keeps using as its own (it does when the window loses the
        // focus). As a child, the page sits inside winit's view.
        #[cfg(target_os = "macos")]
        let webview = {
            let wv = builder.build_as_child(&window).map_err(|e| e.to_string())?;
            super::web_mac::fill_window(&wv);
            super::web_mac::add_edit_menu();
            wv
        };
        #[cfg(not(target_os = "macos"))]
        let webview = builder.build(&window).map_err(|e| e.to_string())?;
        self.window = Some(window);
        self.webview = Some(webview);
        Ok(())
    }

    /// Say `ready` once the first page is there. Not before: until then, wry
    /// on macOS keeps scripts for later and forgets their callbacks.
    fn loaded(&mut self) {
        if self.ready {
            return;
        }
        let Some(wv) = &self.webview else {
            return;
        };
        self.ready = true;
        let _ = wv.evaluate_script_with_callback("navigator.userAgent", |ua| {
            let ua: String = serde_json::from_str(&ua).unwrap_or_default();
            emit(&json!({ "ev": "ready", "ua": ua }));
        });
    }

    #[cfg(windows)]
    fn cookies(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let Some(wv) = &self.webview else {
            return out;
        };
        // The first host wins on clashes.
        for host in self.site.hosts().iter().rev() {
            for c in wv.cookies_for_url(host).unwrap_or_default() {
                out.insert(c.name().to_owned(), c.value().to_owned());
            }
        }
        out
    }

    fn run(&mut self, event_loop: &winit::event_loop::ActiveEventLoop, cmd: Cmd) {
        let (Some(wv), Some(window)) = (&self.webview, &self.window) else {
            return;
        };
        match cmd {
            Cmd::Load { url } => {
                let _ = wv.load_url(&url);
            }
            Cmd::Eval { id, js } => {
                let sent = wv.evaluate_script_with_callback(&js, move |v| {
                    emit(&json!({ "ev": "eval", "id": id, "value": v }));
                });
                if sent.is_err() {
                    emit(&json!({ "ev": "eval", "id": id, "value": Value::Null }));
                }
            }
            Cmd::Show { title } => {
                window.set_title(&title);
                window.set_visible(true);
                window.focus_window();
                #[cfg(target_os = "macos")]
                super::web_mac::bring_to_front(wv);
                let _ = wv.focus();
                emit(&json!({ "ev": "shown", "visible": window.is_visible() }));
            }
            Cmd::Hide => window.set_visible(false),
            #[cfg(target_os = "macos")]
            Cmd::Cookies => super::web_mac::cookies(wv, self.site),
            #[cfg(target_os = "macos")]
            Cmd::SetCookies { cookies } => super::web_mac::set_cookies(wv, self.site, cookies),
            #[cfg(target_os = "macos")]
            Cmd::ClearCookies => super::web_mac::clear_cookies(wv, self.site),
            #[cfg(windows)]
            Cmd::Cookies => emit(&json!({ "ev": "cookies", "cookies": self.cookies() })),
            #[cfg(windows)]
            Cmd::SetCookies { cookies } => {
                let mut failed = Vec::new();
                let domain = wry_domain(self.site.cookie_domain());
                for (name, value) in cookies {
                    // Max-Age only bounds the local copy; the site decides
                    // whether the session holds.
                    let c = wry::cookie::Cookie::build((name, value))
                        .domain(domain.clone())
                        .path("/")
                        .max_age(wry::cookie::time::Duration::days(180))
                        .build();
                    if let Err(e) = wv.set_cookie(&c) {
                        failed.push(format!("{}: {e}", c.name()));
                    }
                }
                if failed.is_empty() {
                    emit(&json!({ "ev": "done" }));
                } else {
                    emit(&json!({ "ev": "done", "error": failed.join("; ") }));
                }
            }
            #[cfg(windows)]
            Cmd::ClearCookies => {
                for host in self.site.hosts() {
                    for c in wv.cookies_for_url(host).unwrap_or_default() {
                        // The jar's domain is lost on the way back (see
                        // `wry_domain`), so delete both the domain cookie
                        // and the host-only one.
                        let Some(domain) = c.domain().map(str::to_owned) else {
                            let _ = wv.delete_cookie(&c);
                            continue;
                        };
                        let mut c = c;
                        c.set_domain(wry_domain(&domain));
                        let _ = wv.delete_cookie(&c);
                        c.set_domain(domain);
                        let _ = wv.delete_cookie(&c);
                    }
                }
                emit(&json!({ "ev": "done" }));
            }
            Cmd::Quit => event_loop.exit(),
        }
    }
}

#[cfg(not(target_os = "linux"))]
impl winit::application::ApplicationHandler<UserEvent> for Helper {
    fn resumed(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {
        if self.webview.is_none()
            && let Err(e) = self.start(event_loop)
        {
            emit(&json!({ "ev": "failed", "error": e }));
            event_loop.exit();
        }
    }

    fn window_event(
        &mut self,
        _: &winit::event_loop::ActiveEventLoop,
        _: winit::window::WindowId,
        event: winit::event::WindowEvent,
    ) {
        if let winit::event::WindowEvent::CloseRequested = event
            && let Some(w) = &self.window
        {
            w.set_visible(false);
            emit(&json!({ "ev": "closed" }));
        }
    }

    fn user_event(&mut self, event_loop: &winit::event_loop::ActiveEventLoop, e: UserEvent) {
        match e {
            UserEvent::Cmd(c) => self.run(event_loop, c),
            UserEvent::Upgrade(url) => {
                if let Some(wv) = &self.webview {
                    let _ = wv.load_url(&url);
                }
            }
            UserEvent::Loaded => self.loaded(),
            #[cfg(target_os = "macos")]
            UserEvent::Strayed => {
                if let Some(wv) = &self.webview {
                    let _ = wv.load_url("about:blank");
                }
            }
            UserEvent::Quit => event_loop.exit(),
        }
    }
}

/// The helper process's `main` (JJWXC default).
#[cfg(not(target_os = "linux"))]
pub fn run_helper(data_dir: PathBuf) -> std::process::ExitCode {
    run_helper_for(Site::Jjwxc, data_dir)
}

/// The helper process's `main` for a specific [`Site`].
#[cfg(not(target_os = "linux"))]
pub fn run_helper_for(site: Site, data_dir: PathBuf) -> std::process::ExitCode {
    let _ = std::fs::create_dir_all(&data_dir);
    #[cfg_attr(windows, allow(unused_mut))]
    let mut builder = winit::event_loop::EventLoop::<UserEvent>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        // Started hidden: 夜读 stays the active app until a window is shown.
        builder.with_activate_ignoring_other_apps(false);
    }
    let event_loop = match builder.build() {
        Ok(l) => l,
        Err(e) => {
            emit(&json!({ "ev": "failed", "error": e.to_string() }));
            return std::process::ExitCode::FAILURE;
        }
    };
    let proxy = event_loop.create_proxy();
    let input = proxy.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str::<Cmd>(&line) {
                Ok(Cmd::Quit) => break,
                Ok(c) => {
                    if input.send_event(UserEvent::Cmd(c)).is_err() {
                        return;
                    }
                }
                Err(_) => {}
            }
        }
        let _ = input.send_event(UserEvent::Quit);
    });
    let mut helper = Helper {
        site,
        data_dir,
        proxy,
        window: None,
        webview: None,
        context: None,
        ready: false,
    };
    match event_loop.run_app(&mut helper) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::FAILURE,
    }
}

#[cfg(target_os = "linux")]
pub use super::web_gtk::{run_helper, run_helper_for};

// ------------------------------------------------------------------- app side

/// What the helper needs, for the error when it doesn't start.
#[cfg(windows)]
const NEEDS: &str = "is WebView2 installed?";
#[cfg(target_os = "macos")]
const NEEDS: &str = "is WebKit available?";
#[cfg(target_os = "linux")]
const NEEDS: &str = "is WebKitGTK 6.0 installed?";

/// The app's handle on the helper. Owned by the JJWXC worker thread; every
/// call waits for its answer.
pub struct Web {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    next_id: u64,
    /// The WebView's own user agent.
    pub user_agent: String,
    alerts: Vec<String>,
    closed: bool,
}

impl Web {
    pub fn start(profile: &Path) -> Result<Web, String> {
        Web::start_for(Site::Jjwxc, profile)
    }

    pub fn start_for(site: Site, profile: &Path) -> Result<Web, String> {
        let label = site.label();
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(exe);
        cmd.arg(site.arg())
            .arg(profile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = hanstat::child_guard::spawn(&mut cmd, |w| eprintln!("{w}"))
            .map_err(|e| format!("Can't start the {label} page helper: {e}"))?;
        let stdin = child.stdin.take().ok_or("no helper stdin")?;
        let stdout = child.stdout.take().ok_or("no helper stdout")?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(v) = serde_json::from_str::<Value>(&line)
                    && tx.send(v).is_err()
                {
                    break;
                }
            }
        });
        let mut web = Web {
            child,
            stdin,
            rx,
            next_id: 0,
            user_agent: String::new(),
            alerts: Vec::new(),
            closed: false,
        };
        let ready = web.wait(Duration::from_secs(30), |v| {
            matches!(v["ev"].as_str(), Some("ready" | "failed")).then(|| v.clone())
        });
        match ready {
            Some(v) if v["ev"] == "ready" => {
                web.user_agent = v["ua"].as_str().unwrap_or_default().to_owned();
                Ok(web)
            }
            Some(v) => Err(format!(
                "The {label} page helper failed: {}",
                v["error"].as_str().unwrap_or("unknown error")
            )),
            None => Err(format!("The {label} page helper didn't start ({NEEDS})")),
        }
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn send(&mut self, v: Value) -> Result<(), String> {
        writeln!(self.stdin, "{v}")
            .and_then(|_| self.stdin.flush())
            .map_err(|_| "The JJWXC page helper stopped".to_owned())
    }

    /// Wait for the first message `pick` takes, keeping alerts and window
    /// closes on the way. `None` on time-out or if the helper stopped.
    fn wait<T>(
        &mut self,
        timeout: Duration,
        mut pick: impl FnMut(&Value) -> Option<T>,
    ) -> Option<T> {
        let until = Instant::now() + timeout;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let v = match self.rx.recv_timeout(left) {
                Ok(v) => v,
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
            };
            match v["ev"].as_str() {
                Some("alert") => {
                    if let Some(m) = v["message"].as_str().filter(|m| !m.trim().is_empty()) {
                        self.alerts.push(m.to_owned());
                    }
                }
                Some("closed") => self.closed = true,
                _ => {}
            }
            if let Some(t) = pick(&v) {
                return Some(t);
            }
        }
    }

    /// Take in alerts and closes already sent.
    pub fn poll(&mut self) {
        let _ = self.wait(Duration::ZERO, |_| None::<()>);
    }

    /// Run `js` in the page; its result as JSON (`None`: no answer in time).
    pub fn eval(&mut self, js: &str, timeout: Duration) -> Option<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "op": "eval", "id": id, "js": js }))
            .ok()?;
        let raw = self.wait(timeout, |v| {
            (v["ev"] == "eval" && v["id"] == id).then(|| v["value"].clone())
        })?;
        // The value is the result serialised as JSON.
        serde_json::from_str(raw.as_str()?).ok()
    }

    pub fn load(&mut self, url: &str) -> Result<(), String> {
        self.send(json!({ "op": "load", "url": url }))
    }

    pub fn show(&mut self, title: &str) -> Result<(), String> {
        self.closed = false;
        self.send(json!({ "op": "show", "title": title }))
    }

    pub fn hide(&mut self) -> Result<(), String> {
        self.send(json!({ "op": "hide" }))
    }

    pub fn cookies(&mut self) -> Result<BTreeMap<String, String>, String> {
        self.send(json!({ "op": "cookies" }))?;
        let v = self
            .wait(Duration::from_secs(10), |v| {
                (v["ev"] == "cookies").then(|| v["cookies"].clone())
            })
            .ok_or("The JJWXC page helper didn't answer")?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }

    pub fn set_cookies(&mut self, cookies: &BTreeMap<String, String>) -> Result<(), String> {
        self.send(json!({ "op": "set_cookies", "cookies": cookies }))?;
        let v = self
            .wait(Duration::from_secs(10), |v| {
                (v["ev"] == "done").then(|| v.clone())
            })
            .ok_or("The JJWXC page helper didn't answer")?;
        match v["error"].as_str() {
            Some(e) => Err(format!("Can't put the JJWXC sign-in back: {e}")),
            None => Ok(()),
        }
    }

    pub fn clear_cookies(&mut self) -> Result<(), String> {
        self.send(json!({ "op": "clear_cookies" }))?;
        self.wait(Duration::from_secs(10), |v| {
            (v["ev"] == "done").then_some(())
        })
        .ok_or_else(|| "The JJWXC page helper didn't answer".to_owned())
    }

    pub fn take_alerts(&mut self) -> Vec<String> {
        self.poll();
        std::mem::take(&mut self.alerts)
    }

    pub fn clear_alerts(&mut self) {
        self.poll();
        self.alerts.clear();
    }

    /// The user closed the shown window since [`Web::show`].
    pub fn take_closed(&mut self) -> bool {
        self.poll();
        std::mem::take(&mut self.closed)
    }
}

impl Drop for Web {
    fn drop(&mut self) {
        let _ = self.send(json!({ "op": "quit" }));
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        assert_eq!(
            jjwxc_host("https://m.jjwxc.net/vip/1/2"),
            Some((true, "m.jjwxc.net"))
        );
        assert_eq!(
            jjwxc_host("http://my.jjwxc.net:80/x"),
            Some((false, "my.jjwxc.net"))
        );
        assert_eq!(jjwxc_host("https://evil.com/?jjwxc.net"), None);
        assert_eq!(jjwxc_host("https://jjwxc.net.evil.com/"), None);
        assert_eq!(jjwxc_host("javascript:alert(1)"), None);

        assert_eq!(
            gongzicp_host("https://www.gongzicp.com/login/signIn"),
            Some((true, "www.gongzicp.com"))
        );
        assert_eq!(
            gongzicp_host("https://open.weixin.qq.com/connect/qrconnect?appid=1"),
            Some((true, "open.weixin.qq.com"))
        );
        assert_eq!(
            gongzicp_host("https://webapi.gongzicp.com/index/redirect"),
            Some((true, "webapi.gongzicp.com"))
        );
        assert_eq!(gongzicp_host("https://gongzicp.com.evil.com/"), None);
        assert_eq!(gongzicp_host("https://evil.com/?open.weixin.qq.com"), None);
    }

    #[test]
    fn cookie_domains() {
        for host in HOSTS {
            assert!(cookie_reaches(".jjwxc.net", host), "{host}");
            assert!(!cookie_reaches("jjwxc.net", host), "{host}");
            assert!(!cookie_reaches(".wxc.net", host), "{host}");
            assert!(!cookie_reaches(".example.com", host), "{host}");
        }
        assert!(cookie_reaches("m.jjwxc.net", HOSTS[0]));
        assert!(cookie_reaches(".m.jjwxc.net", HOSTS[0]));
        assert!(!cookie_reaches("m.jjwxc.net", HOSTS[1]));
    }
}
