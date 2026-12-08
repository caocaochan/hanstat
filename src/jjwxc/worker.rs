//! The JJWXC work, off the UI thread: one thread owns the page helper
//! ([`Web`]) and the HTTP [`Client`], and runs sign-in and downloads as the
//! Android app's `JjwxcScreen.kt` does.

use super::client::{ChapterInfo, Client, Fetch, Jar, Novel};
use super::epub::{self, Heading};
use super::store::{self, BookState, Store};
use super::web::Web;
use crate::secret::Slot;
use eframe::egui;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

pub const LOGIN_URL: &str = "https://m.jjwxc.net/my/login?login_mode=jjwxc";

/// The sign-in, kept as well as in the WebView's jar, in case that loses it.
const SESSION: Slot = Slot {
    what: "JJWXC session",
    file: "jjwxc.session",
    entropy: b"hanstat jjwxc session",
    service: "hanstat: JJWXC",
    account: "jjwxc-session",
    purpose: "jjwxc-session",
    label: "hanstat: JJWXC session",
};

/// JJWXC's new-device check as the app shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodePrompt {
    /// Masked address JJWXC shows, e.g. abc*******@pm.me.
    pub target: String,
    pub via_phone: bool,
    /// An error JJWXC reported on the code page, if any.
    pub error: Option<String>,
}

pub enum Task {
    /// Start the page helper, restore the saved sign-in and check it.
    Open,
    SignIn {
        email: String,
        password: String,
    },
    SendCode,
    Verify {
        code: String,
    },
    /// Show JJWXC's own page for a step the app can't do.
    ShowPage,
    /// Back from that page or the code step to the sign-in form.
    BackToSignIn,
    LoadNovel(String),
    Download {
        novel: Box<Novel>,
        chosen: Vec<u32>,
        /// The book's state when it is in the Library (its chapters stay).
        previous: Option<Box<BookState>>,
        folder: PathBuf,
        /// Put the author's notes in the book.
        notes: bool,
    },
    SignOut,
}

pub struct Built {
    pub path: PathBuf,
    pub id: String,
    /// The Library id before, and where each old spine item now is.
    pub before: Option<(String, Vec<u32>)>,
}

pub enum Event {
    /// The page helper can't run.
    Unavailable(String),
    SignIn(Option<String>),
    SignedIn,
    SignInFailed(String),
    Code(CodePrompt),
    CodeState {
        countdown: Option<u32>,
        status: Option<String>,
        error: Option<String>,
    },
    /// JJWXC's own page is shown.
    Page,
    Novel(Result<(Novel, Option<egui::ColorImage>), String>),
    Progress {
        done: usize,
        total: usize,
        label: String,
    },
    Finished {
        built: Option<Built>,
        message: String,
        problem: bool,
        sign_in: bool,
    },
}

pub struct Worker {
    tx: Sender<Task>,
    pub rx: Receiver<Event>,
    pub stop: Arc<AtomicBool>,
}

impl Worker {
    pub fn start(ctx: &egui::Context) -> Worker {
        let (tx, tasks) = channel();
        let (events, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let mut w = Run {
            web: None,
            client: None,
            store: Store::new(),
            events,
            ctx: ctx.clone(),
            stop: stop.clone(),
            mode: Mode::Idle,
            code_err: String::new(),
            last_page_check: Instant::now(),
        };
        std::thread::Builder::new()
            .name("jjwxc".into())
            .spawn(move || w.run(tasks))
            .expect("can start a thread");
        Worker { tx, rx, stop }
    }

    pub fn push(&self, t: Task) {
        let _ = self.tx.send(t);
    }
}

#[derive(PartialEq)]
enum Mode {
    Idle,
    Code,
    Page,
}

struct Run {
    web: Option<Web>,
    client: Option<Client>,
    store: Store,
    events: Sender<Event>,
    ctx: egui::Context,
    stop: Arc<AtomicBool>,
    mode: Mode,
    code_err: String,
    last_page_check: Instant,
}

const LOGIN_PROBE: &str = r#"(() => {
  const visible = el => !!el && !!(el.offsetWidth || el.offsetHeight || el.getClientRects().length);
  const text = el => el ? (el.innerText || '').trim() : '';
  const send = document.querySelector('.sendcode');
  const code = document.getElementById('checkdevicecode');
  const title = document.getElementById('current_device_title');
  const captcha = document.querySelector('#captcha_wrapper *');
  return {
    host: location.host, path: location.pathname,
    ready: document.readyState,
    marker: window.__yedu === 1,
    form: !!document.getElementById('loginname'),
    err: text(document.getElementById('errormessage')),
    code: visible(code),
    codeTitle: text(title),
    tip: text(document.querySelector('.deviceTip')),
    send: text(send),
    sendDisabled: !!send && ['disabled', 'true'].includes(String(send.getAttribute('disabled'))),
    challenge: visible(captcha) || (visible(title) && !visible(code))
  };
})()"#;

const VIP_PROBE: &str = r#"(() => {
  if (window.__yeduStale) return { status: 'navigating' };
  if (location.pathname.indexOf(__PATH__) !== 0) {
    if (location.pathname.indexOf('/login') >= 0) return { status: 'locked', signIn: true };
    return { status: 'navigating' };
  }
  const text = document.body ? document.body.innerText || '' : '';
  const li = document.querySelector('ul.content_ul > li');
  if (!li) {
    if (text.includes('请先登') || text.includes('请登入') || text.includes('请登录')) return { status: 'locked', signIn: true };
    if (text.includes('需要购买') || text.includes('购买本章') || text.includes('订阅本章')) return { status: 'locked', signIn: false };
    if (text.includes('访问过于频繁') || text.includes('操作过于频繁')) return { status: 'rate' };
    if (text.includes('Unable to Complete Request')) return { status: 'error', detail: 'unable to complete request' };
    return { status: 'waiting' };
  }
  const t = (li.textContent || '').trim();
  if (!t || t.includes('vip内容加载中') || t.length < 40) return { status: 'waiting' };
  if (t.includes('vip内容加载失败') || t.includes('vip内容解码错误')) return { status: 'error', detail: t.slice(0, 80) };
  const m = (document.documentElement.innerHTML || '').match(/jjwxcfont_[a-zA-Z0-9_]+/);
  const note = document.getElementById('note_str');
  return { status: 'ok', html: li.innerHTML, note: note ? note.innerHTML || '' : '', font: m ? m[0] : '' };
})()"#;

const PROBE_WAIT: Duration = Duration::from_secs(3);

enum Outcome {
    Success,
    Page,
    Code(CodePrompt),
    Failed(String),
}

/// JJWXC's error text without its "click here to go back" tail.
fn clean_error(text: &str) -> String {
    let t = text.split("，请点此返回").next().unwrap_or(text);
    t.split("请点此返回").next().unwrap_or(t).trim().to_owned()
}

/// The code page's own instructions sit where errors go; they are not one.
fn code_page_error(err: &str) -> Option<String> {
    let e = clean_error(err);
    (!e.is_empty() && !e.starts_with("请根据提示输入验证码")).then_some(e)
}

fn code_prompt(state: &Value) -> CodePrompt {
    static EMAIL: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"[\w.*+-]+@[\w.-]+").unwrap());
    static PHONE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\d[\d*]{6,}\d").unwrap());
    let tip = state["tip"].as_str().unwrap_or("");
    let title = state["codeTitle"].as_str().unwrap_or("");
    let target = EMAIL
        .find(tip)
        .or_else(|| PHONE.find(tip))
        .map_or(String::new(), |m| m.as_str().to_owned());
    CodePrompt {
        target,
        via_phone: title.contains("手机") || title.contains("短信"),
        error: code_page_error(state["err"].as_str().unwrap_or("")),
    }
}

fn js_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

impl Run {
    fn send(&self, e: Event) {
        let _ = self.events.send(e);
        self.ctx.request_repaint();
    }

    fn run(&mut self, tasks: Receiver<Task>) {
        loop {
            let wait = match self.mode {
                Mode::Idle => Duration::from_secs(3600),
                Mode::Code => Duration::from_millis(500),
                Mode::Page => Duration::from_millis(1000),
            };
            match tasks.recv_timeout(wait) {
                Ok(t) => self.task(t),
                Err(RecvTimeoutError::Timeout) => self.tick(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn web(&mut self) -> Result<&mut Web, String> {
        if self.web.as_mut().is_some_and(|w| !w.alive()) {
            self.web = None;
            self.client = None;
        }
        if self.web.is_none() {
            let profile = hanstat::models::app_dir().join("jjwxc").join("webview");
            let web = Web::start(&profile)?;
            self.client = Some(Client::new(
                web.user_agent.clone(),
                Jar::default(),
                hanstat::models::app_dir().join("jjwxc"),
            ));
            self.web = Some(web);
        }
        Ok(self.web.as_mut().unwrap())
    }

    fn client(&self) -> &Client {
        self.client.as_ref().expect("started with the page helper")
    }

    fn saved() -> Option<BTreeMap<String, String>> {
        let text = SESSION.load().ok()??;
        let v: Value = serde_json::from_str(&text).ok()?;
        serde_json::from_value(v.get("cookies")?.clone()).ok()
    }

    /// The jar for HTTP requests: the saved copy, topped up by the WebView's.
    fn refresh_jar(&mut self) -> BTreeMap<String, String> {
        let current = self
            .web
            .as_mut()
            .and_then(|w| w.cookies().ok())
            .unwrap_or_default();
        let mut merged = Self::saved().unwrap_or_default();
        merged.extend(current.clone());
        if let Some(c) = &self.client {
            c.jar.set_all(merged);
        }
        current
    }

    /// Keep what the WebView holds now. Only after a signed-in check passed.
    fn keep_session(&mut self) {
        let current = self.refresh_jar();
        if current.is_empty() {
            return;
        }
        let payload = serde_json::json!({
            "savedAt": hanstat::history::now(),
            "cookies": current,
        });
        if let Err(e) = SESSION.store(&payload.to_string()) {
            eprintln!("JJWXC: can't save the sign-in: {e}");
        }
    }

    fn signed_in(&mut self) -> bool {
        self.refresh_jar();
        self.client().check_signed_in().unwrap_or(false)
    }

    fn task(&mut self, t: Task) {
        if let Err(e) = self.web() {
            self.send(Event::Unavailable(e));
            return;
        }
        match t {
            Task::Open => self.open(),
            Task::SignIn { email, password } => {
                self.mode = Mode::Idle;
                let outcome = self.sign_in(&email, &password);
                self.outcome(outcome);
            }
            Task::SendCode => self.send_code(),
            Task::Verify { code } => self.verify(&code),
            Task::ShowPage => {
                self.mode = Mode::Page;
                self.last_page_check = Instant::now();
                if let Ok(w) = self.web() {
                    let _ = w.show("Sign in to JJWXC · 夜读");
                }
                self.send(Event::Page);
            }
            Task::BackToSignIn => {
                self.mode = Mode::Idle;
                if let Ok(w) = self.web() {
                    let _ = w.hide();
                    let _ = w.load(LOGIN_URL);
                }
            }
            Task::LoadNovel(id) => {
                let r = self.client().fetch_novel(&id).map(|n| {
                    let cover = self.cover(&n).and_then(|b| thumbnail(&b));
                    (n, cover)
                });
                self.send(Event::Novel(r));
            }
            Task::Download {
                novel,
                chosen,
                previous,
                folder,
                notes,
            } => {
                self.stop.store(false, Ordering::Relaxed);
                let e = self.download(&novel, &chosen, previous.as_deref(), &folder, notes);
                self.send(e);
            }
            Task::SignOut => {
                self.mode = Mode::Idle;
                let _ = SESSION.store("");
                if let Ok(w) = self.web() {
                    let _ = w.clear_cookies();
                    let _ = w.load(LOGIN_URL);
                }
                self.refresh_jar();
                self.send(Event::SignIn(None));
            }
        }
    }

    fn open(&mut self) {
        let saved = Self::saved();
        if let Some(saved) = &saved {
            // Put the saved sign-in back where the jar lost it.
            let current = self.web().and_then(|w| w.cookies()).unwrap_or_default();
            let missing: BTreeMap<String, String> = saved
                .iter()
                .filter(|(k, _)| !current.contains_key(*k))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if !missing.is_empty()
                && let Ok(w) = self.web()
                && let Err(e) = w.set_cookies(&missing)
            {
                eprintln!("JJWXC: {e}");
            }
        }
        let current = self.refresh_jar();
        if saved.is_none() {
            // The jar may hold a sign-in with no saved copy (an older run).
            if current.contains_key("sid") && self.signed_in() {
                self.keep_session();
                self.send(Event::SignedIn);
            } else {
                self.back_to_sign_in(None);
            }
            return;
        }
        self.send(Event::SignedIn);
        match self.client().check_signed_in() {
            Ok(true) => self.keep_session(),
            Ok(false) => self.back_to_sign_in(Some(
                "Your JJWXC sign-in has expired. Sign in again.".into(),
            )),
            Err(_) => {} // offline: let the user try anyway
        }
    }

    fn back_to_sign_in(&mut self, notice: Option<String>) {
        self.mode = Mode::Idle;
        if let Ok(w) = self.web() {
            let _ = w.hide();
            let _ = w.load(LOGIN_URL);
        }
        self.send(Event::SignIn(notice));
    }

    fn outcome(&mut self, o: Outcome) {
        match o {
            Outcome::Success => {
                self.mode = Mode::Idle;
                self.send(Event::SignedIn);
            }
            Outcome::Page => self.task(Task::ShowPage),
            Outcome::Code(p) => {
                self.mode = Mode::Code;
                self.code_err = self.login_state().map_or(String::new(), |s| {
                    s["err"].as_str().unwrap_or("").to_owned()
                });
                self.send(Event::Code(p));
            }
            Outcome::Failed(m) => self.send(Event::SignInFailed(m)),
        }
    }

    fn login_state(&mut self) -> Option<Value> {
        self.web().ok()?.eval(LOGIN_PROBE, PROBE_WAIT)
    }

    fn sign_in(&mut self, email: &str, password: &str) -> Outcome {
        let mut ready = false;
        for _ in 0..50 {
            if let Some(s) = self.login_state()
                && s["ready"] == "complete"
            {
                if s["form"] == true && s["code"] != true {
                    ready = true;
                    break;
                }
                if s["form"] != true && self.signed_in() {
                    self.keep_session();
                    return Outcome::Success;
                }
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        if !ready {
            if let Ok(w) = self.web() {
                let _ = w.load(LOGIN_URL);
            }
            return Outcome::Failed(
                "Couldn’t reach the JJWXC sign-in page. Check the connection and try again.".into(),
            );
        }
        // Since 2026-12-08 the form carries a Shumei captcha (#captcha_wrapper)
        // whose answer JJWXC wants with the form ("6018:请校验验证码~"
        // without it). Then the page is shown with the form filled in, and it
        // submits itself once the captcha passes (its callback fills
        // .shumei_captcha_rid); Mode::Page watches for what comes next.
        let fill = format!(
            r#"(() => {{
  const f = document.getElementById('login');
  document.getElementById('loginname').value = {};
  document.getElementById('loginpass').value = {};
  const rule = document.getElementById('login_registerRule'); if (rule) rule.checked = true;
  const keep = f.querySelector('input[name=cookietime]'); if (keep) keep.checked = true;
  const err = document.getElementById('errormessage'); if (err) err.innerHTML = '';
  const rid = f.querySelector('.shumei_captcha_rid');
  if (document.getElementById('captcha_wrapper') && rid && !rid.value) {{
    const t = setInterval(() => {{
      if (!rid.value) return;
      clearInterval(t);
      window.__yedu = 1;
      document.getElementById('login_button').click();
    }}, 300);
    return 'captcha';
  }}
  window.__yedu = 1;
  document.getElementById('login_button').click();
  return 'ok';
}})()"#,
            js_string(email),
            js_string(password)
        );
        let Ok(w) = self.web() else {
            return Outcome::Failed("The JJWXC page helper stopped".into());
        };
        w.clear_alerts();
        if w.eval(&fill, PROBE_WAIT).as_ref().and_then(Value::as_str) == Some("captcha") {
            return Outcome::Page;
        }
        self.await_login("")
    }

    /// After a click that posts the login form (marked with window.__yedu =
    /// 1 first): wait for the next page, or an error the page writes without
    /// leaving, and say what JJWXC wants next.
    fn await_login(&mut self, baseline_err: &str) -> Outcome {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(400));
            if let Some(a) = self
                .web()
                .ok()
                .and_then(|w| w.take_alerts().into_iter().next())
            {
                return Outcome::Failed(clean_error(&a));
            }
            let Some(s) = self.login_state() else {
                continue;
            };
            if s["marker"] == true {
                let err = s["err"].as_str().unwrap_or("");
                if !err.trim().is_empty() && err != baseline_err {
                    return Outcome::Failed(clean_error(err));
                }
                continue;
            }
            if s["ready"] != "complete" {
                continue;
            }
            if s["code"] == true {
                return Outcome::Code(code_prompt(&s));
            }
            if s["challenge"] == true {
                return Outcome::Page;
            }
            if s["form"] != true
                && s["host"].as_str().unwrap_or("").ends_with("jjwxc.net")
                && self.signed_in()
            {
                self.keep_session();
                return Outcome::Success;
            }
            let err = clean_error(s["err"].as_str().unwrap_or(""));
            if !err.is_empty() {
                return Outcome::Failed(err);
            }
            return if self.signed_in() {
                self.keep_session();
                Outcome::Success
            } else {
                Outcome::Page
            };
        }
        Outcome::Page
    }

    fn send_code(&mut self) {
        let js = r#"(() => {
  if (typeof getCodeDevice === 'function') { getCodeDevice(); return 'ok'; }
  const b = document.querySelector('.sendcode'); if (b) { b.click(); return 'ok'; }
  return 'none';
})()"#;
        if let Ok(w) = self.web() {
            w.eval(js, PROBE_WAIT);
        }
        self.send(Event::CodeState {
            countdown: None,
            status: Some("Sending…".into()),
            error: None,
        });
    }

    fn verify(&mut self, code: &str) {
        let before = self
            .login_state()
            .and_then(|s| s["err"].as_str().map(str::to_owned))
            .unwrap_or_default();
        let js = format!(
            r#"(() => {{
  const i = document.getElementById('checkdevicecode');
  i.value = {};
  if (window.jQuery) jQuery(i).trigger('input');
  const b = document.getElementById('login_button');
  b.removeAttribute('disabled');
  window.__yedu = 1;
  b.click();
  return 'ok';
}})()"#,
            js_string(code)
        );
        if let Ok(w) = self.web() {
            w.clear_alerts();
            w.eval(&js, PROBE_WAIT);
        }
        match self.await_login(&before) {
            Outcome::Code(p) => {
                self.mode = Mode::Code;
                self.send(Event::CodeState {
                    countdown: None,
                    status: None,
                    error: Some(p.error.unwrap_or_else(|| {
                        "JJWXC didn’t accept that code. Check it, or send a new one.".into()
                    })),
                });
            }
            Outcome::Failed(m) => {
                self.mode = Mode::Code;
                self.send(Event::CodeState {
                    countdown: None,
                    status: None,
                    error: Some(m),
                });
            }
            o => self.outcome(o),
        }
        self.code_err = self
            .login_state()
            .and_then(|s| s["err"].as_str().map(str::to_owned))
            .unwrap_or_default();
    }

    /// While a step waits on JJWXC: mirror the code page (countdown, "code
    /// sent", errors), or watch JJWXC's own page for the sign-in to finish.
    fn tick(&mut self) {
        match self.mode {
            Mode::Idle => {}
            Mode::Code => {
                let alerts = self.web().map(|w| w.take_alerts()).unwrap_or_default();
                let (mut status, mut error) = (None, None);
                for a in alerts {
                    if a.contains("成功") {
                        status = Some("Code sent.".to_owned());
                    } else {
                        error = Some(clean_error(&a));
                    }
                }
                let Some(s) = self.login_state() else {
                    return;
                };
                let countdown = (s["sendDisabled"] == true)
                    .then(|| {
                        let t = s["send"].as_str().unwrap_or("");
                        let digits: String = t
                            .chars()
                            .skip_while(|c| !c.is_ascii_digit())
                            .take_while(char::is_ascii_digit)
                            .collect();
                        digits.parse().ok()
                    })
                    .flatten();
                let err = s["err"].as_str().unwrap_or("").to_owned();
                if err != self.code_err {
                    self.code_err = err.clone();
                    if let Some(e) = code_page_error(&err) {
                        error = Some(e);
                    }
                }
                self.send(Event::CodeState {
                    countdown,
                    status,
                    error,
                });
            }
            Mode::Page => {
                if self.web().map(|w| w.take_closed()).unwrap_or(true) {
                    self.mode = Mode::Idle;
                    self.back_to_sign_in(None);
                    return;
                }
                let Some(s) = self.login_state() else {
                    return;
                };
                if s["ready"] != "complete" {
                    return;
                }
                // Past the captcha, a new device's code step: back to the
                // app's own form for it.
                if s["code"] == true {
                    if let Ok(w) = self.web() {
                        let _ = w.hide();
                    }
                    self.outcome(Outcome::Code(code_prompt(&s)));
                    return;
                }
                if s["form"] != true && self.signed_in() {
                    self.keep_session();
                    self.mode = Mode::Idle;
                    if let Ok(w) = self.web() {
                        let _ = w.hide();
                    }
                    self.send(Event::SignedIn);
                }
            }
        }
    }

    fn cover(&self, novel: &Novel) -> Option<Vec<u8>> {
        if let Some(b) = self.store.cover(&novel.id) {
            return Some(b);
        }
        let b = self.client().fetch_cover(novel.cover_url.as_deref()?)?;
        let _ = self.store.save_cover(&novel.id, &b);
        Some(b)
    }

    /// VIP text is decrypted by JJWXC's own scripts, so it is read from the
    /// rendered page.
    fn fetch_vip(&mut self, novel: &str, number: u32) -> Fetch {
        let path = format!("/vip/{novel}/{number}");
        let probe = VIP_PROBE.replace("__PATH__", &js_string(&path));
        let Ok(w) = self.web() else {
            return Fetch::Failed("The JJWXC page helper stopped".into());
        };
        // Mark the page being left so the probe never judges it.
        w.eval("window.__yeduStale = 1", PROBE_WAIT);
        if let Err(e) = w.load(&format!("https://m.jjwxc.net{path}")) {
            return Fetch::Failed(e);
        }
        let until = Instant::now() + Duration::from_secs(25);
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(300));
            let Some(v) = self.web().ok().and_then(|w| w.eval(&probe, PROBE_WAIT)) else {
                continue;
            };
            match v["status"].as_str() {
                Some("ok") => {
                    let font = v["font"].as_str().filter(|f| !f.is_empty());
                    return self.client().decode(
                        v["html"].as_str().unwrap_or(""),
                        v["note"].as_str().unwrap_or(""),
                        font,
                    );
                }
                Some("locked") => {
                    return Fetch::Locked {
                        sign_in: v["signIn"] == true,
                    };
                }
                Some("rate") => return Fetch::RateLimited,
                Some("error") => {
                    return Fetch::Failed(v["detail"].as_str().unwrap_or("error").to_owned());
                }
                _ => {}
            }
        }
        Fetch::Failed("timed out".into())
    }

    fn progress(&self, done: usize, total: usize, label: impl Into<String>) {
        self.send(Event::Progress {
            done,
            total,
            label: label.into(),
        });
    }

    fn download(
        &mut self,
        novel: &Novel,
        chosen: &[u32],
        previous: Option<&BookState>,
        folder: &std::path::Path,
        notes: bool,
    ) -> Event {
        self.refresh_jar();
        let in_book: HashSet<u32> = previous
            .map(|p| p.chapters.iter().copied().collect())
            .unwrap_or_default();
        let by_number: BTreeMap<u32, &ChapterInfo> =
            novel.chapters.iter().map(|c| (c.number, c)).collect();
        // Chapters in the book whose saved text is gone are fetched again so
        // the rebuild keeps them; with notes, so are those saved before notes
        // were kept.
        let store = self.store.clone();
        let missing = |n: u32| {
            store.chapter(&novel.id, n).is_none() || (notes && store.note(&novel.id, n).is_none())
        };
        let mut targets: Vec<u32> = chosen
            .iter()
            .copied()
            .chain(in_book.iter().copied().filter(|n| missing(*n)))
            .filter(|n| by_number.contains_key(n))
            .collect();
        targets.sort_unstable();
        targets.dedup();
        let (mut added, mut not_bought, mut failed) = (Vec::new(), Vec::new(), Vec::new());
        let (mut sign_in, mut rate_limited) = (false, false);
        let mut last_network: Option<Instant> = None;
        let total = targets.len();
        for (index, &number) in targets.iter().enumerate() {
            if self.stop.load(Ordering::Relaxed) || sign_in || rate_limited {
                break;
            }
            let chapter = by_number[&number];
            self.progress(index, total, Heading::of(chapter).toc_label());
            if !missing(number) {
                added.push(number);
                continue;
            }
            let mut attempt = 0;
            loop {
                let gap = Duration::from_millis(if chapter.vip { 2000 } else { 500 });
                if let Some(t) = last_network {
                    let since = t.elapsed();
                    if since < gap {
                        std::thread::sleep(gap - since);
                    }
                }
                let result = if chapter.vip {
                    self.fetch_vip(&novel.id, number)
                } else {
                    self.client().fetch_free_chapter(&novel.id, number)
                };
                last_network = Some(Instant::now());
                match result {
                    Fetch::Ok(text) => {
                        let saved = self
                            .store
                            .save_chapter(&novel.id, number, &text.lines)
                            .and_then(|_| self.store.save_note(&novel.id, number, &text.note));
                        if let Err(e) = saved {
                            eprintln!("JJWXC: {e}");
                            failed.push(number);
                        } else {
                            added.push(number);
                        }
                    }
                    Fetch::Locked { sign_in: false } => not_bought.push(number),
                    Fetch::Locked { sign_in: true } => {
                        // A page read in passing can look signed out: ask the
                        // account page before giving up.
                        self.refresh_jar();
                        match self.client().check_signed_in() {
                            Ok(false) => sign_in = true,
                            _ if attempt == 0 => {
                                attempt += 1;
                                std::thread::sleep(Duration::from_secs(2));
                                continue;
                            }
                            _ => failed.push(number),
                        }
                    }
                    Fetch::RateLimited if attempt == 0 => {
                        attempt += 1;
                        self.progress(index, total, "JJWXC asked to slow down — waiting 30 s…");
                        std::thread::sleep(Duration::from_secs(30));
                        continue;
                    }
                    Fetch::RateLimited => rate_limited = true,
                    Fetch::Failed(e) if attempt == 0 => {
                        eprintln!("JJWXC: chapter {number}: {e}");
                        attempt += 1;
                        std::thread::sleep(Duration::from_secs(3));
                        continue;
                    }
                    Fetch::Failed(e) => {
                        eprintln!("JJWXC: chapter {number}: {e}");
                        failed.push(number);
                    }
                }
                break;
            }
        }
        self.progress(total, total, "Building the book…");

        let mut final_numbers: Vec<u32> = in_book
            .iter()
            .chain(&added)
            .copied()
            .filter(|n| by_number.contains_key(n))
            .collect();
        final_numbers.sort_unstable();
        final_numbers.dedup();
        let new_ones: Vec<u32> = final_numbers
            .iter()
            .copied()
            .filter(|n| !in_book.contains(n))
            .collect();
        let mut built = None;
        let mut build_error = None;
        let notes_changed = previous.is_some_and(|p| p.notes != notes);
        if !new_ones.is_empty() || notes_changed {
            match self.build(novel, &final_numbers, previous, folder, notes) {
                Ok(b) => built = Some(b),
                Err(e) => build_error = Some(e),
            }
        }

        let list = |n: &[u32]| {
            let shown: Vec<String> = n.iter().take(8).map(|n| format!("第{n}章")).collect();
            let mut s = shown.join("、");
            if n.len() > 8 {
                s.push('…');
            }
            s
        };
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        let stopped = self.stop.load(Ordering::Relaxed);
        let mut lines = Vec::new();
        match (&build_error, new_ones.len(), in_book.is_empty()) {
            (Some(e), _, _) => lines.push(format!("Couldn’t write the book: {e}")),
            (None, 0, _) if notes_changed => lines.push(if notes {
                "Added the author’s notes to the book.".to_owned()
            } else {
                "Took the author’s notes out of the book.".to_owned()
            }),
            (None, 0, _) => lines.push("No new chapters were added.".to_owned()),
            (None, n, true) => lines.push(format!(
                "Added 《{}》 to your library with {n} chapter{}.",
                novel.title,
                plural(n)
            )),
            (None, n, false) => lines.push(format!(
                "Added {n} chapter{} to 《{}》.",
                plural(n),
                novel.title
            )),
        }
        if !not_bought.is_empty() {
            lines.push(format!("Not bought on JJWXC: {}.", list(&not_bought)));
        }
        if !failed.is_empty() {
            lines.push(format!(
                "Couldn’t download: {}. Try them again later.",
                list(&failed)
            ));
        }
        if rate_limited {
            lines.push(
                "JJWXC asked to slow down, so the download stopped. Try again in a few minutes."
                    .into(),
            );
        }
        if sign_in {
            lines.push("JJWXC signed you out. Sign in again to download VIP chapters.".into());
        }
        if stopped {
            lines.push("Stopped early.".into());
        }
        Event::Finished {
            problem: built.is_none()
                || !not_bought.is_empty()
                || !failed.is_empty()
                || rate_limited
                || sign_in,
            sign_in: sign_in && new_ones.is_empty(),
            built,
            message: lines.join("\n"),
        }
    }

    fn build(
        &mut self,
        novel: &Novel,
        numbers: &[u32],
        previous: Option<&BookState>,
        folder: &std::path::Path,
        notes: bool,
    ) -> Result<Built, String> {
        let texts: Vec<(&ChapterInfo, Vec<String>, Vec<String>)> = numbers
            .iter()
            .filter_map(|n| {
                let info = novel.chapters.iter().find(|c| c.number == *n)?;
                let note = if notes {
                    self.store.note(&novel.id, *n).unwrap_or_default()
                } else {
                    Vec::new()
                };
                Some((info, self.store.chapter(&novel.id, *n)?, note))
            })
            .collect();
        let mut chapters: Vec<epub::Chapter> = texts
            .iter()
            .map(|(info, p, note)| epub::Chapter {
                info,
                paragraphs: p,
                note,
            })
            .collect();
        let cover = self.cover(novel);
        let now = hanstat::history::now() as i64;
        let built = epub::write(novel, cover.as_deref(), &mut chapters, now)?;
        // The novel's own file again (even out of the Library), or a new one.
        let path = match self.store.state(&novel.id) {
            Some(s) => s.path,
            None => free_path(
                folder,
                &store::file_name(&novel.title, &novel.id),
                &novel.id,
            ),
        };
        store::write_atomically(&path, &built.bytes)?;
        let id = hanstat::history::file_id(&path)
            .map_err(|e| format!("Can't read {} back: {e}", path.display()))?;
        let before = previous.map(|p| {
            let map = p
                .spine
                .iter()
                .enumerate()
                .map(|(i, sid)| built.spine.iter().position(|x| x == sid).unwrap_or(i) as u32)
                .collect();
            (p.book_id.clone(), map)
        });
        self.store.save_state(&BookState {
            novel_id: novel.id.clone(),
            title: novel.title.clone(),
            author: novel.author.clone(),
            path: path.clone(),
            book_id: id.clone(),
            chapters: chapters.iter().map(|c| c.info.number).collect(),
            spine: built.spine,
            notes,
        })?;
        Ok(Built { path, id, before })
    }
}

/// `name` in `folder`, or with the novel id added if a file of that name is
/// already there.
fn free_path(folder: &std::path::Path, name: &str, id: &str) -> PathBuf {
    let p = folder.join(name);
    if !p.exists() {
        return p;
    }
    let stem = name.strip_suffix(".epub").unwrap_or(name);
    folder.join(format!("{stem} [{id}].epub"))
}

/// A cover for the window: big enough for its cover cards at 200% scale.
pub(super) fn thumbnail(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = img.thumbnail(300, 420).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jjwxc_errors() {
        assert_eq!(clean_error("密码错误，请点此返回"), "密码错误");
        assert_eq!(code_page_error("请根据提示输入验证码……"), None);
        assert_eq!(code_page_error("验证码错误").as_deref(), Some("验证码错误"));
        let p = code_prompt(&serde_json::json!({
            "tip": "验证码已发送至 abc*****@pm.me",
            "codeTitle": "邮箱验证",
            "err": ""
        }));
        assert_eq!(p.target, "abc*****@pm.me");
        assert!(!p.via_phone);
    }
}
