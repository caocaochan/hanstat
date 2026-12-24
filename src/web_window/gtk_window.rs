//! The browser window on Linux: GTK 4 and WebKitGTK 6.0, as JJWXC's.

use super::{Cmd, Said, listen, next_picture, say};
use hanstat_comics::web;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use webkit6::prelude::*;
use webkit6::{gdk, gtk};

const LOOK: &str = "Look up this page";

/// Websites, and what they make themselves.
fn may_load(uri: &str) -> bool {
    web::allowed(uri)
        || ["about:", "blob:", "data:"]
            .iter()
            .any(|s| uri.starts_with(s))
}

fn told(view: &webkit6::WebView) -> Option<(String, String)> {
    let url = view.uri()?.to_string();
    let title = view.title().unwrap_or_default().to_string();
    web::allowed(&url).then_some((url, title))
}

fn button(icon: &str, tip: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tip)
        .build()
}

/// Sends a picture of what is on the screen to 夜读.
fn look(view: &webkit6::WebView, pictures: &Path) {
    let Some((url, title)) = told(view) else {
        return;
    };
    let (view, picture) = (view.clone(), next_picture(pictures));
    gtk::glib::spawn_future_local(async move {
        let shot = view
            .snapshot_future(
                webkit6::SnapshotRegion::Visible,
                webkit6::SnapshotOptions::NONE,
            )
            .await;
        let saved = shot
            .map_err(|e| e.to_string())
            .and_then(|s| s.save_to_png(&picture).map_err(|e| e.to_string()));
        say(&match saved {
            Ok(()) => Said::Look {
                url,
                title,
                picture,
            },
            Err(e) => Said::Failed {
                why: format!("The page could not be pictured: {e}"),
            },
        });
    });
}

fn browser(profile: &Path) -> (webkit6::WebView, webkit6::NetworkSession) {
    let data = profile.to_string_lossy();
    let cache = profile.join("cache");
    let session = webkit6::NetworkSession::new(Some(data.as_ref()), Some(&cache.to_string_lossy()));
    if let Some(cookies) = session.cookie_manager() {
        cookies.set_persistent_storage(
            &profile.join("cookies.sqlite").to_string_lossy(),
            webkit6::CookiePersistentStorage::Sqlite,
        );
    }
    session.connect_download_started(|_, download| download.cancel());
    let view = webkit6::WebView::builder()
        .network_session(&session)
        .vexpand(true)
        .build();
    if let Some(settings) = WebViewExt::settings(&view) {
        settings.set_allow_file_access_from_file_urls(false);
        settings.set_allow_universal_access_from_file_urls(false);
    }
    view.connect_decide_policy(|view, decision, kind| {
        let uri = decision
            .downcast_ref::<webkit6::NavigationPolicyDecision>()
            .and_then(|d| d.navigation_action())
            .and_then(|a| a.request())
            .and_then(|r| r.uri());
        let good = uri.as_deref().is_some_and(may_load);
        match kind {
            webkit6::PolicyDecisionType::NavigationAction if !good => decision.ignore(),
            // New windows open here.
            webkit6::PolicyDecisionType::NewWindowAction => {
                decision.ignore();
                if let Some(uri) = uri.filter(|u| web::allowed(u)) {
                    let view = view.clone();
                    gtk::glib::idle_add_local_once(move || view.load_uri(&uri));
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
    (view, session)
}

fn build(profile: &Path, pictures: PathBuf) -> (gtk::Window, webkit6::WebView) {
    let (view, _) = browser(profile);
    let back = button("go-previous-symbolic", "Back");
    let forward = button("go-next-symbolic", "Forward");
    let again = button("view-refresh-symbolic", "Load again");
    let keep = button("starred-symbolic", "Bookmark this page");
    let address = gtk::Entry::builder()
        .hexpand(true)
        .input_purpose(gtk::InputPurpose::Url)
        .placeholder_text("Search or enter an address")
        .build();
    let find = gtk::Button::builder()
        .label(LOOK)
        .tooltip_text("Opens a picture of what is on the screen in 夜读 (Ctrl+E)")
        .css_classes(["suggested-action"])
        .build();
    let bar = gtk::Box::builder()
        .spacing(6)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    for part in [&back, &forward, &again] {
        bar.append(part);
    }
    bar.append(&address);
    bar.append(&keep);
    bar.append(&find);
    let all = gtk::Box::new(gtk::Orientation::Vertical, 0);
    all.append(&bar);
    all.append(&view);
    let window = gtk::Window::builder()
        .title("夜读")
        .default_width(1100)
        .default_height(900)
        .child(&all)
        .build();

    let on = |b: &gtk::Button, act: fn(&webkit6::WebView)| {
        let view = view.clone();
        b.connect_clicked(move |_| act(&view));
    };
    on(&back, |v| v.go_back());
    on(&forward, |v| v.go_forward());
    on(&again, |v| v.reload());
    on(&keep, |v| {
        if let Some((url, title)) = told(v) {
            say(&Said::Keep { url, title });
        }
    });
    {
        let (view, pictures) = (view.clone(), pictures.clone());
        find.connect_clicked(move |_| look(&view, &pictures));
    }
    {
        let view = view.clone();
        address.connect_activate(move |a| {
            if let Some(url) = web::address(&a.text()) {
                view.load_uri(&url);
                view.grab_focus();
            }
        });
    }
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let (view, address) = (view.clone(), address.clone());
        keys.connect_key_pressed(move |_, key, _, with| {
            if !with.contains(gdk::ModifierType::CONTROL_MASK) {
                return gtk::glib::Propagation::Proceed;
            }
            match key {
                gdk::Key::e => look(&view, &pictures),
                gdk::Key::l => {
                    address.grab_focus();
                }
                gdk::Key::r => view.reload(),
                _ => return gtk::glib::Propagation::Proceed,
            }
            gtk::glib::Propagation::Stop
        });
    }
    window.add_controller(keys);

    let state = {
        let (back, forward) = (back.clone(), forward.clone());
        move |view: &webkit6::WebView| {
            back.set_sensitive(view.can_go_back());
            forward.set_sensitive(view.can_go_forward());
        }
    };
    state(&view);
    {
        let state = state.clone();
        view.connect_uri_notify(move |view| {
            state(view);
            if !address.has_focus() {
                address.set_text(&view.uri().unwrap_or_default());
            }
        });
    }
    {
        let window = window.clone();
        view.connect_title_notify(move |view| {
            let title = view.title().unwrap_or_default();
            window.set_title(Some(&format!("{title} · 夜读")));
        });
    }
    view.connect_load_changed(move |view, now| {
        state(view);
        if now == webkit6::LoadEvent::Finished
            && let Some((url, title)) = told(view)
        {
            say(&Said::Visited { url, title });
        }
    });
    (window, view)
}

/// The window's process.
pub fn run(profile: PathBuf, pictures: PathBuf) -> ExitCode {
    crate::jjwxc_core::web_gtk::prepare();
    let _ = std::fs::create_dir_all(&profile);
    if let Err(e) = gtk::init() {
        say(&Said::Failed { why: e.to_string() });
        return ExitCode::FAILURE;
    }
    let (window, view) = build(&profile, pictures);
    let main_loop = gtk::glib::MainLoop::new(None, false);
    let stop = main_loop.clone();
    window.connect_close_request(move |_| {
        say(&Said::Closed);
        stop.quit();
        gtk::glib::Propagation::Proceed
    });
    let (tx, rx) = async_channel::unbounded();
    std::thread::spawn(move || listen(|cmd| tx.send_blocking(cmd).is_ok()));
    let stop = main_loop.clone();
    gtk::glib::spawn_future_local(async move {
        while let Ok(cmd) = rx.recv().await {
            match cmd {
                Cmd::Open { url } => {
                    if web::allowed(&url) {
                        view.load_uri(&url);
                    }
                    window.present();
                }
                Cmd::Clear => {
                    let data = view
                        .network_session()
                        .and_then(|s| s.website_data_manager());
                    if let Some(data) = data {
                        let all = webkit6::WebsiteDataTypes::ALL;
                        let (done, cleared) = async_channel::bounded(1);
                        let none = gtk::gio::Cancellable::NONE;
                        data.clear(all, gtk::glib::TimeSpan(0), none, move |_| {
                            let _ = done.try_send(());
                        });
                        let _ = cleared.recv().await;
                    }
                    view.reload();
                }
            }
        }
        stop.quit();
    });
    main_loop.run();
    ExitCode::SUCCESS
}
