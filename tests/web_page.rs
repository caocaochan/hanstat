//! The web pages of the Comics section on Linux: `hanstat --comics-web
//! <profile>` as the only client of the compositor in 夜读, with a page served
//! from this test. It needs WebKitGTK, but no display.
//!
//! Ignored by default; CI runs it:
//! `cargo test --locked --test web_page -- --ignored`.

#![cfg(target_os = "linux")]

use hanstat::web_page::nest::{Held, News, Order, Picture};
use hanstat::web_page::{Browser, Cmd, Said, Told};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const PAGE: &str = "<!doctype html><meta charset=utf-8><title>测试</title>\
<body style='margin:0;height:4000px;background:linear-gradient(#f00 1000px,#00f 1000px)'>\
<input id=i style='position:absolute;left:100px;top:100px;width:300px;height:40px'>\
<canvas id=c width=100 height=100 style='position:absolute;left:0;top:0'></canvas>\
<script>const g=c.getContext('2d');g.fillStyle='#0f0';g.fillRect(0,0,100,100)</script>";

const WAIT: Duration = Duration::from_secs(20);

/// Linux's own numbers for keys and buttons.
const KEY_A: u32 = 30;
const KEY_C: u32 = 46;
const KEY_V: u32 = 47;
const LEFT: u32 = 0x110;

fn serve() -> String {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for client in server.incoming() {
            let Ok(mut client) = client else { break };
            let _ = client.read(&mut [0; 4096]);
            let _ = write!(
                client,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{PAGE}",
                PAGE.len()
            );
        }
    });
    url
}

struct Page {
    browser: Browser,
    said: Receiver<Said>,
    copied: Receiver<String>,
    gone: Receiver<()>,
}

impl Page {
    fn open(profile: &Path) -> Self {
        let (say, said) = channel();
        let (copy, copied) = channel();
        let (go, gone) = channel();
        let exe = Path::new(env!("CARGO_BIN_EXE_hanstat"));
        let browser = Browser::start(exe, profile, move |t| match t {
            Told::Said(s) => {
                let _ = say.send(s);
            }
            Told::News(News::Copied(_, text)) => {
                let _ = copy.send(text);
            }
            Told::News(_) => {}
            Told::Gone => {
                let _ = go.send(());
            }
        })
        .unwrap();
        browser.order(Order::Room {
            page: 1,
            width: 800,
            height: 600,
            scale: 1.5,
        });
        browser.tell(&Cmd::New {
            page: 1,
            script: String::new(),
        });
        Self {
            browser,
            said,
            copied,
            gone,
        }
    }

    /// Shows pictures as a window would, until `done`.
    fn until(&self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < WAIT, "{what}; {}", self.seen());
            self.browser.order(Order::Painted(1));
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// What is on the screen instead, for a failed test.
    fn seen(&self) -> String {
        let shown = self.browser.shown(1);
        let layers = shown.layers.iter().map(|l| {
            let p = &l.picture;
            let at = |x: u32, y: u32| {
                let i = (y.min(p.height - 1) * p.width + x.min(p.width - 1)) as usize * 4;
                p.pixels.get(i..i + 4).map(<[u8]>::to_vec)
            };
            format!(
                "{}x{} as {}x{}: {:?} {:?} {:?}",
                p.width,
                p.height,
                l.width,
                l.height,
                at(75, 75),
                at(400, 400),
                at(1000, 600)
            )
        });
        format!("on the screen: {:?}", layers.collect::<Vec<_>>())
    }

    fn value(&self, script: &str) -> String {
        let (tx, rx) = channel();
        self.browser.ask(1, script, move |v| {
            let _ = tx.send(v);
        });
        let mut got = None;
        self.until(script, |_| {
            got = rx.try_recv().ok();
            got.is_some()
        });
        got.unwrap()
    }

    /// Blue, green, red at a place of the page.
    fn colour(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        let shown = self.browser.shown(1);
        let p: &Arc<Picture> = &shown.layers.first()?.picture;
        let at = (y * p.width as usize + x) * 4;
        p.pixels.get(at..at + 3)?.try_into().ok()
    }

    fn press(&self, code: u32) {
        self.browser.order(Order::Press {
            page: 1,
            code,
            held: Held {
                control: true,
                ..Held::default()
            },
        });
    }
}

#[test]
#[ignore = "needs WebKitGTK"]
fn a_page_draws_scrolls_types_and_ends() {
    let profile = tempfile::tempdir().unwrap();
    let page = Page::open(profile.path());
    let url = serve();
    page.browser.tell(&Cmd::Load { page: 1, url });
    page.until("the page did not load", |p| {
        p.said
            .try_iter()
            .any(|s| s == Said::Loaded { page: 1, why: None })
    });

    // In pixels of the screen, with a canvas over the page.
    page.until("nothing was drawn", |p| {
        p.colour(75, 75) == Some([0, 255, 0]) && p.colour(1000, 600) == Some([0, 0, 255])
    });
    let shown = page.browser.shown(1);
    let first = &shown.layers[0];
    assert_eq!((first.picture.width, first.picture.height), (1200, 900));
    assert_eq!((first.width, first.height), (800.0, 600.0));

    // Typing, and the clipboard both ways.
    page.browser.order(Order::Focus(Some(1)));
    page.browser.order(Order::Pointer {
        page: 1,
        x: 200.0,
        y: 120.0,
    });
    for down in [true, false] {
        page.browser.order(Order::Button { code: LEFT, down });
    }
    page.until("the page does not take text", |p| {
        p.browser.shown(1).typing.is_some()
    });
    page.browser.order(Order::Typed("你好 a".into()));
    page.until("the text did not arrive", |p| {
        p.value("i.value").contains("你好 a")
    });
    page.press(KEY_A);
    page.press(KEY_C);
    let mut copied = None;
    page.until("nothing was copied", |p| {
        copied = p.copied.try_recv().ok();
        copied.is_some()
    });
    assert_eq!(copied.as_deref(), Some("你好 a"));
    page.browser.order(Order::Clipboard("贴".into()));
    page.press(KEY_V);
    page.until("the clipboard was not pasted", |p| {
        p.value("i.value").contains("贴")
    });
    assert!(!page.value("i.value").contains("你好"));

    // The wheel; an answer to `picture` shows where it ended.
    page.browser.order(Order::Pointer {
        page: 1,
        x: 600.0,
        y: 400.0,
    });
    page.until("the page did not scroll", |p| {
        p.browser.order(Order::Wheel {
            x: 0.0,
            y: 100.0,
            steps: Some((0.0, 1.0)),
        });
        p.colour(1000, 600) == Some([255, 0, 0])
    });
    let (tx, rx) = channel();
    page.browser.picture(1, move |p| {
        let _ = tx.send(p.is_some());
    });
    let mut settled = None;
    page.until("the page did not settle", |_| {
        settled = rx.try_recv().ok();
        settled.is_some()
    });
    assert_eq!(settled, Some(true));

    let Page { browser, gone, .. } = page;
    drop(browser);
    assert!(gone.recv_timeout(WAIT).is_ok(), "the process stayed");
}
