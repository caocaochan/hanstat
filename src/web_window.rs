//! *Read on the web* where a website can't be inside 夜读's own window
//! (docs/comics-plan.md §7.6): GPUI and WebKitGTK can't share one on
//! Wayland, and on macOS it is not built yet. This same exe, started with
//! `--comics-web <profile folder> <picture folder>`, is a browser window with
//! *Look up this page*, which hands 夜读 a picture of what is on the screen.
//!
//! One JSON object per line: [`Cmd`] to the window, [`Said`] back. The window
//! ends when it is closed or 夜读 is gone.

use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

#[cfg(target_os = "linux")]
mod gtk_window;
#[cfg(target_os = "linux")]
pub use gtk_window::run;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::run;

pub const ARG: &str = "--comics-web";

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Open {
        url: String,
    },
    /// Forgets cookies and all else the browser keeps.
    Clear,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum Said {
    Visited {
        url: String,
        title: String,
    },
    /// *Look up this page*: the picture is a PNG in the picture folder.
    Look {
        url: String,
        title: String,
        picture: PathBuf,
    },
    /// The bookmark button.
    Keep {
        url: String,
        title: String,
    },
    Failed {
        why: String,
    },
    Closed,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn say(said: &Said) {
    if let Ok(line) = serde_json::to_string(said) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

/// Hands over what 夜读 says, until it is gone.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn listen(mut take: impl FnMut(Cmd) -> bool) {
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { return };
        if let Ok(cmd) = serde_json::from_str(&line)
            && !take(cmd)
        {
            return;
        }
    }
}

/// Where the next picture goes.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn next_picture(folder: &Path) -> PathBuf {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let dir = folder.join(now.unwrap_or_default().as_millis().to_string());
    let _ = std::fs::create_dir_all(&dir);
    dir.join("page.png")
}

/// 夜读's side of the window.
pub struct WebWindow {
    child: Child,
    stdin: ChildStdin,
}

impl WebWindow {
    /// `said` is called on a thread of its own, with [`Said::Closed`] last.
    pub fn start(
        profile: &Path,
        pictures: &Path,
        said: impl Fn(Said) + Send + 'static,
    ) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(exe);
        cmd.args([ARG.as_ref(), profile.as_os_str(), pictures.as_os_str()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = hanstat::child_guard::spawn(&mut cmd, |w| eprintln!("{w}"))
            .map_err(|e| format!("The browser window did not start: {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or("The browser window has no input")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("The browser window has no output")?;
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                match serde_json::from_str(&line) {
                    Ok(Said::Closed) => break,
                    Ok(event) => said(event),
                    Err(_) => {}
                }
            }
            said(Said::Closed);
        });
        Ok(Self { child, stdin })
    }

    /// `false` when the window is gone.
    pub fn tell(&mut self, cmd: &Cmd) -> bool {
        let Ok(line) = serde_json::to_string(cmd) else {
            return false;
        };
        matches!(self.child.try_wait(), Ok(None))
            && writeln!(self.stdin, "{line}")
                .and_then(|()| self.stdin.flush())
                .is_ok()
    }
}

impl Drop for WebWindow {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_speak_the_same() {
        let cmd = serde_json::to_string(&Cmd::Open {
            url: "https://a.example/".into(),
        });
        assert_eq!(cmd.unwrap(), r#"{"op":"open","url":"https://a.example/"}"#);
        let said = r#"{"ev":"look","url":"https://a.example/","title":"一","picture":"p.png"}"#;
        assert!(matches!(
            serde_json::from_str(said),
            Ok(Said::Look { title, .. }) if title == "一"
        ));
    }
}
