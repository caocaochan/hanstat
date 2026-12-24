//! The browser window on macOS: winit with two WKWebViews, 夜读's bar and the
//! page. The bar is a page of its own, which websites can't reach.

use super::{Cmd, Said, listen, next_picture, say};
use block2::RcBlock;
use hanstat_comics::web;
use objc2::AnyThread;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_foundation::{NSDictionary, NSError};
use std::path::PathBuf;
use std::process::ExitCode;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{WebView, WebViewBuilder, WebViewExtMacOS};

const BAR: f64 = 48.0;

/// Buttons and the address.
const BAR_PAGE: &str = r##"<!doctype html><meta charset="utf-8"><style>
:root{color-scheme:light dark}
body{margin:0;height:48px;display:flex;align-items:center;gap:6px;padding:0 10px;box-sizing:border-box;
font:13px -apple-system,sans-serif;background:#f2f2f4;color:#1d1d1f;user-select:none;-webkit-user-select:none}
button{font:inherit;height:30px;min-width:32px;padding:0 9px;border:0;border-radius:7px;background:#0000;color:inherit}
button:hover{background:#0001}
#look{background:#7a45c9;color:#fff;padding:0 13px}
input{font:inherit;flex:1;min-width:60px;height:30px;box-sizing:border-box;padding:0 11px;border:1px solid #0002;border-radius:8px;background:#fff;color:inherit}
@media(prefers-color-scheme:dark){body{background:#26262b;color:#eee}button:hover{background:#fff2}input{background:#1b1b1f;border-color:#fff2}}
</style>
<button data-op="back" title="Back">‹</button><button data-op="forward" title="Forward">›</button>
<button data-op="again" title="Load again">↻</button>
<input id="address" placeholder="Search or enter an address" spellcheck="false" autocapitalize="off">
<button data-op="keep" title="Bookmark this page">☆</button><button id="look" data-op="look">Look up this page</button>
<script>
const say=(op,typed)=>window.ipc.postMessage(JSON.stringify({op,typed}));
const address=document.getElementById('address');
document.querySelectorAll('button').forEach(b=>b.onclick=()=>say(b.dataset.op,''));
address.onfocus=()=>address.select();
address.onkeydown=e=>{if(e.key==='Enter'){say('go',address.value);address.blur()}};
window.here=url=>{if(document.activeElement!==address)address.value=url};
</script>"##;

enum Event {
    Cmd(Cmd),
    /// A button of the bar, and what was typed.
    Bar(String, String),
    Open(String),
    Loaded(String),
    Gone,
}

struct Browser {
    profile: PathBuf,
    pictures: PathBuf,
    out: EventLoopProxy<Event>,
    window: Option<Window>,
    bar: Option<WebView>,
    page: Option<WebView>,
    context: wry::WebContext,
}

fn rect(y: f64, width: f64, height: f64) -> wry::Rect {
    wry::Rect {
        position: LogicalPosition::new(0.0, y).into(),
        size: LogicalSize::new(width, height.max(1.0)).into(),
    }
}

fn may_load(url: &str) -> bool {
    web::allowed(url)
        || ["about:", "blob:", "data:"]
            .iter()
            .any(|s| url.starts_with(s))
}

impl Browser {
    fn build(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let _ = std::fs::create_dir_all(&self.profile);
        let window = event_loop
            .create_window(
                Window::default_attributes()
                    .with_title("夜读")
                    .with_inner_size(winit::dpi::LogicalSize::new(1100.0, 900.0)),
            )
            .map_err(|e| e.to_string())?;
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        let out = self.out.clone();
        let bar = WebViewBuilder::new()
            .with_bounds(rect(0.0, size.width, BAR))
            .with_html(BAR_PAGE)
            .with_navigation_handler(|url| url.starts_with("about:"))
            .with_ipc_handler(move |said| {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(said.body()) {
                    let part = |name: &str| v[name].as_str().unwrap_or_default().to_owned();
                    let _ = out.send_event(Event::Bar(part("op"), part("typed")));
                }
            })
            .build_as_child(&window)
            .map_err(|e| e.to_string())?;
        let (loaded, opened) = (self.out.clone(), self.out.clone());
        let page = WebViewBuilder::new_with_web_context(&mut self.context)
            .with_bounds(rect(BAR, size.width, size.height - BAR))
            .with_url("about:blank")
            .with_navigation_handler(|url| may_load(&url))
            .with_download_started_handler(|_, _| false)
            // New windows open here.
            .with_new_window_req_handler(move |url, _| {
                if web::allowed(&url) {
                    let _ = opened.send_event(Event::Open(url));
                }
                wry::NewWindowResponse::Deny
            })
            .with_on_page_load_handler(move |event, url| {
                if let wry::PageLoadEvent::Finished = event {
                    let _ = loaded.send_event(Event::Loaded(url));
                }
            })
            .build_as_child(&window)
            .map_err(|e| e.to_string())?;
        crate::jjwxc_core::web_mac::add_edit_menu();
        crate::jjwxc_core::web_mac::bring_to_front(&page);
        (self.window, self.bar, self.page) = (Some(window), Some(bar), Some(page));
        Ok(())
    }

    fn place(&self) {
        let (Some(window), Some(bar), Some(page)) = (&self.window, &self.bar, &self.page) else {
            return;
        };
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        let _ = bar.set_bounds(rect(0.0, size.width, BAR));
        let _ = page.set_bounds(rect(BAR, size.width, size.height - BAR));
    }

    fn here(&self) -> Option<(String, String)> {
        let page = self.page.as_ref()?;
        let url = page.url().ok().filter(|u| web::allowed(u))?;
        // SAFETY: on the main thread, as every use of a WebView is.
        let title = unsafe { page.webview().title() };
        Some((url, title.map(|t| t.to_string()).unwrap_or_default()))
    }

    fn open(&self, url: &str) {
        if let Some(page) = self.page.as_ref().filter(|_| web::allowed(url)) {
            let _ = page.load_url(url);
            let _ = page.focus();
        }
    }

    fn pressed(&self, op: &str, typed: &str) {
        let Some(page) = &self.page else {
            return;
        };
        let view = page.webview();
        // SAFETY: on the main thread.
        unsafe {
            match op {
                "back" => drop(view.goBack()),
                "forward" => drop(view.goForward()),
                "again" => drop(view.reload()),
                "go" => {
                    if let Some(url) = web::address(typed) {
                        self.open(&url);
                    }
                }
                "keep" => {
                    if let Some((url, title)) = self.here() {
                        say(&Said::Keep { url, title });
                    }
                }
                "look" => self.look(page),
                _ => {}
            }
        }
    }

    /// Sends a picture of what is on the screen to 夜读.
    fn look(&self, page: &WebView) {
        let Some((url, title)) = self.here() else {
            return;
        };
        let picture = next_picture(&self.pictures);
        let done = RcBlock::new(move |image: *mut NSImage, _: *mut NSError| {
            // SAFETY: WebKit passes a valid image or none.
            let png = unsafe { image.as_ref() }.and_then(png);
            let saved = png.is_some_and(|png| std::fs::write(&picture, png).is_ok());
            say(&if saved {
                Said::Look {
                    url: url.clone(),
                    title: title.clone(),
                    picture: picture.clone(),
                }
            } else {
                Said::Failed {
                    why: "The page could not be pictured.".into(),
                }
            });
        });
        // SAFETY: on the main thread, with a block of the documented type.
        unsafe {
            page.webview()
                .takeSnapshotWithConfiguration_completionHandler(None, &done);
        }
    }
}

fn png(image: &NSImage) -> Option<Vec<u8>> {
    let tiff = image.TIFFRepresentation()?;
    let bitmap = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &tiff)?;
    // SAFETY: no properties, so none of a wrong type.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(png.to_vec())
}

impl ApplicationHandler<Event> for Browser {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none()
            && let Err(why) = self.build(event_loop)
        {
            say(&Said::Failed { why });
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.place(),
            WindowEvent::CloseRequested => {
                say(&Said::Closed);
                event_loop.exit();
            }
            _ => {}
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        match event {
            Event::Cmd(Cmd::Open { url }) => {
                self.open(&url);
                if let (Some(window), Some(page)) = (&self.window, &self.page) {
                    window.focus_window();
                    crate::jjwxc_core::web_mac::bring_to_front(page);
                }
            }
            Event::Cmd(Cmd::Clear) => {
                if let Some(page) = &self.page {
                    let _ = page.clear_all_browsing_data();
                    let _ = page.reload();
                }
            }
            Event::Bar(op, typed) => self.pressed(&op, &typed),
            Event::Open(url) => self.open(&url),
            Event::Loaded(url) => {
                if let (Some(bar), Ok(url)) = (&self.bar, serde_json::to_string(&url)) {
                    let _ = bar.evaluate_script(&format!("here({url})"));
                }
                if let Some((url, title)) = self.here() {
                    if let Some(window) = &self.window {
                        window.set_title(&format!("{title} · 夜读"));
                    }
                    say(&Said::Visited { url, title });
                }
            }
            Event::Gone => event_loop.exit(),
        }
    }
}

/// The window's process.
pub fn run(profile: PathBuf, pictures: PathBuf) -> ExitCode {
    let event_loop = match EventLoop::<Event>::with_user_event().build() {
        Ok(l) => l,
        Err(e) => {
            say(&Said::Failed { why: e.to_string() });
            return ExitCode::FAILURE;
        }
    };
    let input = event_loop.create_proxy();
    std::thread::spawn(move || {
        listen(|cmd| input.send_event(Event::Cmd(cmd)).is_ok());
        let _ = input.send_event(Event::Gone);
    });
    let mut browser = Browser {
        context: wry::WebContext::new(Some(profile.clone())),
        profile,
        pictures,
        out: event_loop.create_proxy(),
        window: None,
        bar: None,
        page: None,
    };
    match event_loop.run_app(&mut browser) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
