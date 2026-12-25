//! The process with the pages: GTK 4 and WebKitGTK 6.0, as JJWXC's.

use super::{Cmd, Said, nest::TITLE};
use hanstat_comics::web::{self, Trouble};
use std::cell::Cell;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;
use webkit6::prelude::*;
use webkit6::{gio, glib, gtk};

/// What scripts of 夜读 say things with, as on the other systems.
const PORT: &str = "Object.defineProperty(window,'ipc',{value:Object.freeze({postMessage:\
    (h=>m=>h.postMessage(m))(window.webkit.messageHandlers.ipc)})});";
/// Two pictures later, all that was done before is on the screen.
const DRAWN: &str =
    "await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));return 1";
/// A page that never gets that far is pictured as it is.
const PATIENCE: Duration = Duration::from_millis(400);

fn say(said: &Said) {
    if let Ok(line) = serde_json::to_string(said) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

/// Websites, and what they make themselves.
fn may_load(uri: &str) -> bool {
    web::allowed(uri)
        || ["about:", "blob:", "data:"]
            .iter()
            .any(|s| uri.starts_with(s))
}

fn session(profile: &Path) -> webkit6::NetworkSession {
    let data = profile.to_string_lossy();
    let cache = profile.join("cache");
    let session = webkit6::NetworkSession::new(Some(data.as_ref()), Some(&cache.to_string_lossy()));
    if let Some(cookies) = session.cookie_manager() {
        cookies.set_persistent_storage(
            &profile.join("cookies.sqlite").to_string_lossy(),
            webkit6::CookiePersistentStorage::Sqlite,
        );
    }
    session
}

fn here(page: u32, view: &webkit6::WebView) {
    if let Some(url) = view.uri() {
        say(&Said::Here {
            page,
            url: url.into(),
            back: view.can_go_back(),
            forward: view.can_go_forward(),
        });
    }
}

/// What a failed load says. `None`: it was stopped.
fn trouble(error: &glib::Error) -> Option<Trouble> {
    if error.matches(webkit6::NetworkError::Cancelled)
        || error.matches(webkit6::PolicyError::FrameLoadInterruptedByPolicyChange)
        || error.matches(gio::IOErrorEnum::Cancelled)
    {
        return None;
    }
    let online = gio::NetworkMonitor::default().is_network_available();
    Some(
        if !online || error.matches(gio::IOErrorEnum::NetworkUnreachable) {
            Trouble::Offline
        } else if error.is::<gio::ResolverError>() {
            Trouble::NoSuchSite
        } else if error.matches(gio::IOErrorEnum::TimedOut) {
            Trouble::Slow
        } else if error.is::<gio::TlsError>() {
            Trouble::Certificate
        } else {
            Trouble::Silent
        },
    )
}

struct Page {
    window: gtk::Window,
    view: webkit6::WebView,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.window.destroy();
    }
}

fn open(page: u32, script: &str, session: &webkit6::NetworkSession) -> Page {
    let scripts = webkit6::UserContentManager::new();
    scripts.register_script_message_handler("ipc", None);
    scripts.connect_script_message_received(Some("ipc"), move |_, said| {
        if said.is_string() {
            say(&Said::Message {
                page,
                json: said.to_str().into(),
            });
        }
    });
    scripts.add_script(&webkit6::UserScript::new(
        &format!("{PORT}\n{script}"),
        webkit6::UserContentInjectedFrames::AllFrames,
        webkit6::UserScriptInjectionTime::Start,
        &[],
        &[],
    ));
    let view = webkit6::WebView::builder()
        .network_session(session)
        .user_content_manager(&scripts)
        .hexpand(true)
        .vexpand(true)
        .build();
    if let Some(settings) = WebViewExt::settings(&view) {
        settings.set_allow_file_access_from_file_urls(false);
        settings.set_allow_universal_access_from_file_urls(false);
        settings.set_enable_developer_extras(false);
        settings.set_enable_back_forward_navigation_gestures(false);
        // WebKitGTK 2.52 does not show what is drawn into an accelerated canvas
        // before something is drawn there again: Bilibili's pages stay empty.
        // Since 2.46; the pictures come here through memory in any case.
        const CANVAS: &str = "enable-2d-canvas-acceleration";
        if settings.find_property(CANVAS).is_some() {
            settings.set_property(CANVAS, false);
        }
    }
    view.connect_decide_policy(move |_, decision, kind| {
        let uri = decision
            .downcast_ref::<webkit6::NavigationPolicyDecision>()
            .and_then(|d| d.navigation_action())
            .and_then(|a| a.request())
            .and_then(|r| r.uri());
        let good = uri.as_deref().is_some_and(may_load);
        match kind {
            webkit6::PolicyDecisionType::NavigationAction if !good => {
                decision.ignore();
                say(&Said::Blocked { page });
            }
            webkit6::PolicyDecisionType::NewWindowAction => {
                decision.ignore();
                if let Some(url) = uri {
                    say(&Said::NewWindow {
                        page,
                        url: url.into(),
                    });
                }
            }
            _ => return false,
        }
        true
    });
    // Camera, microphone, place, notifications.
    view.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    view.connect_context_menu(|_, _, _| true);
    view.connect_print(|_, _| true);
    view.connect_run_file_chooser(|_, request| {
        request.cancel();
        true
    });
    view.connect_uri_notify(move |view| here(page, view));
    if let Some(list) = view.back_forward_list() {
        let view = view.downgrade();
        list.connect_local("changed", false, move |_| {
            if let Some(view) = view.upgrade() {
                here(page, &view);
            }
            None
        });
    }
    view.connect_title_notify(move |view| {
        say(&Said::Title {
            page,
            title: view.title().unwrap_or_default().into(),
        });
    });
    let failed = Rc::new(Cell::new(false));
    let bad = Rc::clone(&failed);
    view.connect_load_failed(move |_, _, _, error| {
        bad.set(true);
        say(&Said::Loaded {
            page,
            why: trouble(error).map(|t| t.text().into()),
        });
        true
    });
    let bad = Rc::clone(&failed);
    view.connect_load_failed_with_tls_errors(move |_, _, _, _| {
        bad.set(true);
        say(&Said::Loaded {
            page,
            why: Some(Trouble::Certificate.text().into()),
        });
        true
    });
    view.connect_load_changed(move |view, now| match now {
        webkit6::LoadEvent::Started => {
            failed.set(false);
            say(&Said::Leaving {
                page,
                url: view.uri().unwrap_or_default().into(),
            });
        }
        webkit6::LoadEvent::Committed => here(page, view),
        webkit6::LoadEvent::Finished if !failed.get() => {
            say(&Said::Loaded { page, why: None });
        }
        _ => {}
    });
    let ours = view.downgrade();
    session.connect_download_started(move |_, download| {
        if download.web_view() == ours.upgrade() {
            say(&Said::Download { page });
        }
    });
    view.connect_web_process_terminated(move |_, _| say(&Said::Crashed { page }));
    let window = gtk::Window::builder()
        .title(format!("{TITLE}{page}"))
        .decorated(false)
        .default_width(1280)
        .default_height(900)
        .child(&view)
        .build();
    window.present();
    view.grab_focus();
    Page { window, view }
}

/// Answers once what the page did so far is with 夜读's display.
fn settle(view: webkit6::WebView, ask: u64) {
    glib::spawn_future_local(async move {
        let drawn = view.call_async_javascript_function_future(DRAWN, None, None, None);
        let _ = glib::future_with_timeout(PATIENCE, drawn).await;
        let (done, wait) = async_channel::bounded(1);
        let left = Cell::new(2);
        view.queue_draw();
        view.add_tick_callback(move |_, _| {
            left.set(left.get() - 1);
            if left.get() > 0 {
                return glib::ControlFlow::Continue;
            }
            let _ = done.try_send(());
            glib::ControlFlow::Break
        });
        let _ = glib::future_with_timeout(PATIENCE, wait.recv()).await;
        view.display().flush();
        say(&Said::Answer {
            ask,
            json: String::new(),
        });
    });
}

fn belongs(name: &str, host: &str) -> bool {
    let of = |inner: &str, outer: &str| {
        inner == outer
            || inner
                .strip_suffix(outer)
                .is_some_and(|rest| rest.ends_with('.'))
    };
    of(name, host) || of(host, name)
}

async fn clear(session: &webkit6::NetworkSession, hosts: Option<Vec<String>>) {
    let Some(data) = session.website_data_manager() else {
        return;
    };
    let (all, none) = (webkit6::WebsiteDataTypes::ALL, gio::Cancellable::NONE);
    let (done, wait) = async_channel::bounded(1);
    let Some(hosts) = hosts else {
        data.clear(all, glib::TimeSpan(0), none, move |_| {
            let _ = done.try_send(());
        });
        let _ = wait.recv().await;
        return;
    };
    let Ok(kept) = data.fetch_future(all).await else {
        return;
    };
    let theirs: Vec<_> = kept
        .iter()
        .filter(|d| {
            let name = d.name().unwrap_or_default();
            hosts.iter().any(|h| belongs(&name, h))
        })
        .collect();
    if !theirs.is_empty() {
        data.remove(all, &theirs, none, move |_| {
            let _ = done.try_send(());
        });
        let _ = wait.recv().await;
    }
}

async fn obey(cmd: Cmd, pages: &mut HashMap<u32, Page>, session: &webkit6::NetworkSession) {
    // Nobody waits for a page that is gone.
    let nothing = |ask| {
        say(&Said::Answer {
            ask,
            json: String::new(),
        });
    };
    let run = |view: &webkit6::WebView, script: &str| {
        view.evaluate_javascript(script, None, None, gio::Cancellable::NONE, |_| {});
    };
    match cmd {
        Cmd::New { page, script } => {
            pages.insert(page, open(page, &script, session));
        }
        Cmd::Close { page } => {
            pages.remove(&page);
        }
        Cmd::Load { page, url } => {
            if let Some(p) = pages.get(&page).filter(|_| web::allowed(&url)) {
                p.view.load_uri(&url);
            }
        }
        Cmd::Reload { page } => {
            if let Some(p) = pages.get(&page) {
                p.view.reload();
            }
        }
        Cmd::Stop { page } => {
            if let Some(p) = pages.get(&page) {
                p.view.stop_loading();
            }
        }
        Cmd::Back { page } => {
            if let Some(p) = pages.get(&page) {
                p.view.go_back();
            }
        }
        Cmd::Forward { page } => {
            if let Some(p) = pages.get(&page) {
                p.view.go_forward();
            }
        }
        Cmd::Run { page, script } => {
            if let Some(p) = pages.get(&page) {
                run(&p.view, &script);
            }
        }
        Cmd::Ask { page, ask, script } => {
            if let Some(p) = pages.get(&page) {
                let none = gio::Cancellable::NONE;
                p.view
                    .evaluate_javascript(&script, None, None, none, move |value| {
                        let json = value.ok().and_then(|v| v.to_json(0));
                        say(&Said::Answer {
                            ask,
                            json: json.unwrap_or_default().into(),
                        });
                    });
            } else {
                nothing(ask);
            }
        }
        Cmd::Settle { page, ask } => {
            if let Some(p) = pages.get(&page) {
                settle(p.view.clone(), ask);
            } else {
                nothing(ask);
            }
        }
        Cmd::ClearSites { hosts } => clear(session, Some(hosts)).await,
        Cmd::ClearAll => clear(session, None).await,
    }
}

/// The process's `main`.
pub fn run(profile: PathBuf) -> ExitCode {
    crate::jjwxc_core::web_gtk::prepare();
    let _ = std::fs::create_dir_all(&profile);
    if let Err(e) = gtk::init() {
        say(&Said::Failed {
            why: format!("The browser did not start: {e}"),
        });
        return ExitCode::FAILURE;
    }
    let session = session(&profile);
    session.connect_download_started(|_, download| download.cancel());
    let (tx, rx) = async_channel::unbounded();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { return };
            if let Ok(cmd) = serde_json::from_str::<Cmd>(&line)
                && tx.send_blocking(cmd).is_err()
            {
                return;
            }
        }
    });
    let main_loop = glib::MainLoop::new(None, false);
    let stop = main_loop.clone();
    glib::spawn_future_local(async move {
        let mut pages = HashMap::new();
        while let Ok(cmd) = rx.recv().await {
            obey(cmd, &mut pages, &session).await;
        }
        stop.quit();
    });
    main_loop.run();
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::belongs;

    #[test]
    fn cookies_of_a_whole_domain_belong_to_its_sites() {
        assert!(belongs("bilibili.com", "manga.bilibili.com"));
        assert!(belongs("manga.bilibili.com", "manga.bilibili.com"));
        assert!(!belongs("libili.com", "manga.bilibili.com"));
        assert!(!belongs("example.com", "manga.bilibili.com"));
    }
}
