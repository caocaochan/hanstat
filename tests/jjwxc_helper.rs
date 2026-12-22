//! The JJWXC page helper (`hanstat --jjwxc-web <profile>`) driven over its
//! JSON-lines protocol, offline and without signing in: scripts, alerts,
//! cookies, the JJWXC-only rule for top-level pages and showing the window.
//!
//! Ignored by default: it needs a WebView and a display. CI runs it on macOS
//! and, under Xvfb, on Linux:
//! `xvfb-run -a cargo test --locked --test jjwxc_helper -- --ignored`.

#![cfg(any(windows, target_os = "macos", target_os = "linux"))]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

struct Helper {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    profile: std::path::PathBuf,
    /// Alerts seen on the way, as the app's `Web` keeps them.
    alerts: Vec<String>,
}

impl Helper {
    fn start() -> Helper {
        let profile =
            std::env::temp_dir().join(format!("hanstat-jjwxc-helper-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        let mut child = Command::new(env!("CARGO_BIN_EXE_hanstat"))
            .arg("--jjwxc-web")
            .arg(&profile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start the helper");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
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
        Helper {
            child,
            stdin,
            rx,
            profile,
            alerts: Vec::new(),
        }
    }

    fn send(&mut self, v: Value) {
        writeln!(self.stdin, "{v}").unwrap();
        self.stdin.flush().unwrap();
    }

    /// The first message `pick` takes within `secs`.
    fn wait<T>(&mut self, secs: u64, mut pick: impl FnMut(&Value) -> Option<T>) -> Option<T> {
        let until = Instant::now() + Duration::from_secs(secs);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let v = self.rx.recv_timeout(left).ok()?;
            if v["ev"] == "alert" {
                self.alerts
                    .push(v["message"].as_str().unwrap_or_default().to_owned());
            }
            if let Some(t) = pick(&v) {
                return Some(t);
            }
        }
    }

    fn eval(&mut self, id: u64, js: &str) -> Value {
        self.send(json!({ "op": "eval", "id": id, "js": js }));
        let raw = self
            .wait(20, |v| {
                (v["ev"] == "eval" && v["id"] == id).then(|| v["value"].clone())
            })
            .expect("eval answered");
        serde_json::from_str(raw.as_str().expect("eval value is JSON text")).unwrap()
    }

    fn cookies(&mut self) -> Value {
        self.send(json!({ "op": "cookies" }));
        self.wait(10, |v| (v["ev"] == "cookies").then(|| v["cookies"].clone()))
            .expect("cookies answered")
    }

    fn done(&mut self) {
        self.wait(10, |v| (v["ev"] == "done").then_some(()))
            .expect("done");
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}

#[test]
#[ignore = "needs a WebView and a display"]
fn helper_protocol_round_trip() {
    let mut h = Helper::start();
    let ua = h
        .wait(60, |v| match v["ev"].as_str() {
            Some("ready") => Some(Ok(v["ua"].as_str().unwrap_or_default().to_owned())),
            Some("failed") => Some(Err(v["error"].to_string())),
            _ => None,
        })
        .expect("the helper said ready or failed")
        .expect("the helper started");
    assert!(ua.starts_with("Mozilla/5.0"), "user agent {ua:?}");

    assert_eq!(h.eval(1, "1 + 1"), json!(2));
    assert_eq!(h.eval(2, "({ a: [1, '二'] })"), json!({ "a": [1, "二"] }));

    // Cookies go into the jar for .jjwxc.net, come back (read for
    // m./my./www.jjwxc.net, so a host-only jjwxc.net cookie wouldn't), and go
    // again. No page has loaded yet.
    h.send(json!({ "op": "set_cookies", "cookies": { "yedu_test": "1" } }));
    h.done();
    assert_eq!(h.cookies()["yedu_test"], json!("1"));
    h.send(json!({ "op": "clear_cookies" }));
    h.done();
    assert!(h.cookies().get("yedu_test").is_none());

    // A top-level page off JJWXC is refused: the view stays on about:blank.
    h.send(json!({ "op": "load", "url": "https://example.com/" }));
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(h.eval(3, "location.href"), json!("about:blank"));

    // Alerts and confirms reach the app; confirm answers yes.
    assert_eq!(h.eval(4, "confirm('确定？')"), json!(true));
    let _ = h.wait(2, |_| None::<()>);
    assert_eq!(h.alerts, ["确定？"]);

    // The window comes up when asked, and the page still answers in it and
    // after it's hidden again.
    h.send(json!({ "op": "show", "title": "测试" }));
    let visible = h.wait(10, |v| (v["ev"] == "shown").then(|| v["visible"].clone()));
    assert_eq!(visible, Some(json!(true)));
    assert_eq!(h.eval(5, "2 + 2"), json!(4));
    h.send(json!({ "op": "hide" }));
    assert_eq!(h.eval(6, "3 + 3"), json!(6));

    // Quit: the helper leaves by itself.
    h.send(json!({ "op": "quit" }));
    let asked = Instant::now();
    while matches!(h.child.try_wait(), Ok(None)) && asked.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        !matches!(h.child.try_wait(), Ok(None)),
        "the helper didn't quit"
    );
}
