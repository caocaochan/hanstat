//! Websites inside 夜读's window on Linux (docs/comics-plan.md §7.6).
//!
//! GPUI and GTK can't share a window, least of all on Wayland. So this same
//! exe, started with `--comics-web <profile folder>`, runs WebKitGTK without
//! being on the screen: its display is [`nest`], and 夜读 paints what arrives
//! there. One process holds all pages, because they share cookies.
//!
//! What is not drawing or input goes over the process's own input and output,
//! one JSON object per line: [`Cmd`] to it, [`Said`] back.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod gtk;
pub mod nest;
pub use gtk::run;

use nest::{Nest, News, Order, Picture, Shown, locked};

pub const ARG: &str = "--comics-web";

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    /// A page, with the script that runs in it before its own.
    New {
        page: u32,
        script: String,
    },
    Close {
        page: u32,
    },
    Load {
        page: u32,
        url: String,
    },
    Reload {
        page: u32,
    },
    Stop {
        page: u32,
    },
    Back {
        page: u32,
    },
    Forward {
        page: u32,
    },
    Run {
        page: u32,
        script: String,
    },
    /// Wants the value of a script.
    Ask {
        page: u32,
        ask: u64,
        script: String,
    },
    /// Wants an answer once everything done so far is drawn.
    Settle {
        page: u32,
        ask: u64,
    },
    /// Forgets what these sites keep.
    ClearSites {
        hosts: Vec<String>,
    },
    ClearAll,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum Said {
    /// From the script in the page; not to be trusted.
    Message {
        page: u32,
        json: String,
    },
    Leaving {
        page: u32,
        url: String,
    },
    Here {
        page: u32,
        url: String,
        back: bool,
        forward: bool,
    },
    Title {
        page: u32,
        title: String,
    },
    /// Loaded, or why not.
    Loaded {
        page: u32,
        why: Option<String>,
    },
    NewWindow {
        page: u32,
        url: String,
    },
    Blocked {
        page: u32,
    },
    Download {
        page: u32,
    },
    /// The part that runs the page is gone.
    Crashed {
        page: u32,
    },
    Answer {
        ask: u64,
        json: String,
    },
    /// There is no browser.
    Failed {
        why: String,
    },
}

impl Said {
    /// The page it is about.
    pub fn page(&self) -> Option<u32> {
        match self {
            Said::Message { page, .. }
            | Said::Leaving { page, .. }
            | Said::Here { page, .. }
            | Said::Title { page, .. }
            | Said::Loaded { page, .. }
            | Said::NewWindow { page, .. }
            | Said::Blocked { page }
            | Said::Download { page }
            | Said::Crashed { page } => Some(*page),
            Said::Answer { .. } | Said::Failed { .. } => None,
        }
    }
}

/// What 夜读 is told.
pub enum Told {
    Said(Said),
    News(News),
    /// The process ended.
    Gone,
}

type Asks = Arc<Mutex<HashMap<u64, Box<dyn FnOnce(String) + Send>>>>;

/// The process with the pages. It ends when this is dropped.
pub struct Browser {
    child: Option<Child>,
    stdin: Option<Mutex<ChildStdin>>,
    nest: Nest,
    asks: Asks,
    asked: AtomicU64,
    alive: Arc<AtomicBool>,
}

impl Browser {
    /// `told` is called on threads of its own, with [`Told::Gone`] last. To be
    /// called on the main thread: the process ends with the thread that
    /// started it.
    pub fn start(
        exe: &Path,
        profile: &Path,
        told: impl Fn(Told) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let told = Arc::new(told);
        let tell = Arc::clone(&told);
        let (nest, theirs) = Nest::new(move |news| tell(Told::News(news)))?;
        let mut cmd = Command::new(exe);
        cmd.arg(ARG)
            .arg(profile)
            .env("WAYLAND_SOCKET", theirs.as_raw_fd().to_string())
            .env("GDK_BACKEND", "wayland")
            // Pictures come through shared memory.
            .env("GSK_RENDERER", "cairo")
            // Text of input methods comes through the display.
            .env_remove("GTK_IM_MODULE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if std::env::var_os("HANSTAT_WEB_LOG").is_none() {
            cmd.stderr(Stdio::null());
        }
        let fd = theirs.as_raw_fd();
        // SAFETY: only a call that is allowed between fork and exec. The
        // descriptor stays open until the child runs.
        unsafe {
            cmd.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = crate::child_guard::spawn(&mut cmd, |w| eprintln!("{w}"))
            .map_err(|e| format!("The browser did not start: {e}"))?;
        drop(theirs);
        let stdin = child.stdin.take().map(Mutex::new);
        let stdout = child.stdout.take().ok_or("The browser has no output")?;
        let asks = Asks::default();
        let waiting = Arc::clone(&asks);
        let alive = Arc::new(AtomicBool::new(true));
        let lives = Arc::clone(&alive);
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                match serde_json::from_str(&line) {
                    Ok(Said::Answer { ask, json }) => {
                        let then = locked(&waiting).remove(&ask);
                        if let Some(then) = then {
                            then(json);
                        }
                    }
                    Ok(said) => told(Told::Said(said)),
                    Err(_) => {}
                }
            }
            lives.store(false, Ordering::Relaxed);
            locked(&waiting).clear();
            told(Told::Gone);
        });
        Ok(Self {
            child: Some(child),
            stdin,
            nest,
            asks,
            asked: AtomicU64::new(0),
            alive,
        })
    }

    /// Whether the process still runs, as far as is known.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    pub fn tell(&self, cmd: &Cmd) {
        if let (Some(stdin), Ok(line)) = (&self.stdin, serde_json::to_string(cmd)) {
            let mut to = locked(stdin);
            let _ = writeln!(to, "{line}").and_then(|()| to.flush());
        }
    }

    pub fn order(&self, order: Order) {
        self.nest.order(order);
    }

    pub fn shown(&self, page: u32) -> Shown {
        self.nest.shown(page)
    }

    fn later(&self, then: impl FnOnce(String) + Send + 'static) -> u64 {
        let ask = self.asked.fetch_add(1, Ordering::Relaxed);
        locked(&self.asks).insert(ask, Box::new(then));
        ask
    }

    /// `then` gets the value of a script as JSON, or is dropped.
    pub fn ask(&self, page: u32, script: &str, then: impl FnOnce(String) + Send + 'static) {
        let ask = self.later(then);
        self.tell(&Cmd::Ask {
            page,
            ask,
            script: script.to_owned(),
        });
    }

    /// `then` gets the page as it looks once all that was done is drawn.
    pub fn picture(&self, page: u32, then: impl FnOnce(Option<Arc<Picture>>) + Send + 'static) {
        let Ok(order) = self.nest.sender() else {
            return then(None);
        };
        let ask = self.later(move |_| order(Order::Now(page, Box::new(then))));
        self.tell(&Cmd::Settle { page, ask });
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        // It ends by itself then, and writes what it has to.
        self.stdin = None;
        let Some(mut child) = self.child.take() else {
            return;
        };
        std::thread::spawn(move || {
            for _ in 0..40 {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_speak_the_same() {
        let cmd = serde_json::to_string(&Cmd::Load {
            page: 3,
            url: "https://a.example/".into(),
        });
        let text = r#"{"op":"load","page":3,"url":"https://a.example/"}"#;
        assert_eq!(cmd.unwrap(), text);
        let said = r#"{"ev":"title","page":3,"title":"一"}"#;
        let said: Said = serde_json::from_str(said).unwrap();
        assert_eq!(said.page(), Some(3));
    }
}
