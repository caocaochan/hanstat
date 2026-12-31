#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[path = "desktop/app.rs"]
mod app;
#[path = "desktop/app_icon.rs"]
mod app_icon;
#[path = "desktop/backup.rs"]
mod backup;
#[path = "desktop/bilibili_tab.rs"]
mod bilibili_tab;
#[path = "desktop/book_report_export.rs"]
mod book_report_export;
#[path = "desktop/catalogues_backend.rs"]
mod catalogues_backend;
#[path = "desktop/charts.rs"]
mod charts;
#[path = "desktop/comic_clock.rs"]
mod comic_clock;
#[path = "desktop/comic_reader.rs"]
mod comic_reader;
#[path = "desktop/comics_tab.rs"]
mod comics_tab;
#[path = "desktop/components.rs"]
mod components;
#[path = "desktop/cover_panel.rs"]
mod cover_panel;
#[path = "desktop/diagnostics.rs"]
mod diagnostics;
#[path = "desktop/dict_popup.rs"]
mod dict_popup;
#[cfg(test)]
#[path = "desktop/edit_book_tests.rs"]
mod edit_book_tests;
#[path = "desktop/emblems.rs"]
mod emblems;
#[path = "desktop/firewall.rs"]
mod firewall;
#[path = "desktop/fonts.rs"]
mod fonts;
#[path = "desktop/gongzicp_backend.rs"]
mod gongzicp_backend;
#[path = "desktop/myrics_backend.rs"]
mod myrics_backend;
#[path = "desktop/replace.rs"]
mod replace;
#[cfg(test)]
#[path = "desktop/replace_tests.rs"]
mod replace_tests;
#[path = "desktop/review_browse.rs"]
mod review_browse;
#[path = "desktop/review_controller.rs"]
mod review_controller;
#[path = "desktop/review_deck.rs"]
mod review_deck;
#[path = "desktop/review_edit.rs"]
mod review_edit;
#[path = "desktop/review_import.rs"]
mod review_import;
#[path = "desktop/review_link.rs"]
mod review_link;
#[path = "desktop/review_sound.rs"]
mod review_sound;
#[path = "desktop/review_tab.rs"]
mod review_tab;
use hanstat_dict::gloss;
#[path = "desktop/dropbox_link.rs"]
mod dropbox_link;
#[path = "desktop/icons.rs"]
mod icons;
#[path = "desktop/lastingtales.rs"]
mod lastingtales;
#[path = "desktop/mascot.rs"]
mod mascot;
#[path = "desktop/media_controls.rs"]
mod media_controls;
#[path = "desktop/motion.rs"]
mod motion;
#[path = "desktop/place.rs"]
mod place;
#[path = "desktop/popup_select.rs"]
mod popup_select;
#[path = "desktop/presets.rs"]
mod presets;
#[path = "desktop/quote_export.rs"]
mod quote_export;
#[path = "desktop/reader_history.rs"]
mod reader_history;
#[path = "desktop/reader_state.rs"]
mod reader_state;
#[path = "desktop/saved_words.rs"]
mod saved_words;
#[path = "desktop/script_view.rs"]
mod script_view;
#[path = "desktop/search_panel.rs"]
mod search_panel;
#[path = "desktop/stats_engine.rs"]
mod stats_engine;
#[path = "desktop/store.rs"]
mod store;
#[path = "desktop/sync_backend.rs"]
mod sync_backend;
#[path = "desktop/sync_files.rs"]
mod sync_files;
#[path = "desktop/sync_status.rs"]
mod sync_status;
#[path = "desktop/text_input.rs"]
mod text_input;
#[path = "desktop/theme.rs"]
mod theme;
#[path = "desktop/tts_engine.rs"]
mod tts_engine;
#[path = "desktop/typography.rs"]
mod typography;
#[path = "desktop/views/mod.rs"]
mod views;
#[path = "desktop/vn.rs"]
mod vn;
#[path = "desktop/vn_art.rs"]
mod vn_art;
#[path = "desktop/web_tab.rs"]
mod web_tab;
#[path = "desktop/web_view.rs"]
mod web_view;

use crate::app::{Route, YeduApp};
use crate::store::{MIN_WINDOW_H, MIN_WINDOW_W, load_window_geometry, persist_window_bounds};
use gpui::{
    App, Application, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions,
    point, prelude::*, px, size,
};

fn main() -> std::process::ExitCode {
    // Support `--jjwxc-web` and `--gongzicp-web` helper subprocesses launched by `hanstat::jjwxc_core::web`
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    if let Some(site) = match std::env::args().nth(1).as_deref() {
        Some(hanstat::jjwxc_core::web::ARG) => Some(hanstat::jjwxc_core::web::Site::Jjwxc),
        Some(hanstat::jjwxc_core::web::GONGZICP_ARG) => {
            Some(hanstat::jjwxc_core::web::Site::Gongzicp)
        }
        _ => None,
    } {
        let profile = std::env::args_os()
            .nth(2)
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        return hanstat::jjwxc_core::web::run_helper_for(site, profile);
    }

    // The browser of websites in the window, started by `hanstat::web_page`.
    #[cfg(target_os = "linux")]
    if std::env::args().nth(1).as_deref() == Some(hanstat::web_page::ARG) {
        let profile = std::env::args_os().nth(2).map(std::path::PathBuf::from);
        return hanstat::web_page::run(profile.unwrap_or_default());
    }

    // Comics' text recognition, started by `hanstat::ocr`.
    if std::env::args().nth(1).as_deref() == Some(hanstat::ocr::WORKER_ARG) {
        return hanstat::ocr::run_worker(std::env::args_os().skip(2));
    }

    // Lets phones through Windows Firewall, started by `firewall::allow`.
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some(firewall::ARG) {
        return firewall::run_helper();
    }

    // Cards of a folder to look at, before there is a tab for them.
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--cards") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        return views::review::gallery::run(&args);
    }

    diagnostics::install_panic_log();
    hanstat::saver::defer();

    let mut initial_route = Route::Home;
    // Opened with 夜读 from a file manager.
    let mut files = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        if a == "--tab" {
            match args.next().as_deref().and_then(|a| a.to_str()) {
                Some("comics") => initial_route = Route::Comics,
                Some("review") => initial_route = Route::Review,
                Some("progress") => initial_route = Route::Progress,
                Some("library" | "history" | "path" | "stats") => initial_route = Route::Library,
                _ => {}
            }
        } else if std::path::Path::new(&a).exists() {
            files.push(std::path::PathBuf::from(a));
        }
    }

    Application::new()
        .with_assets(icons::ReedAssets)
        .run(move |cx: &mut App| {
            icons::register_ui_fonts(cx);

            let saved = load_window_geometry();
            let win_size = size(
                px(saved.width.clamp(MIN_WINDOW_W, 3840.0)),
                px(saved.height.clamp(MIN_WINDOW_H, 2400.0)),
            );
            let (display_id, bounds) = match (saved.x, saved.y) {
                (Some(x), Some(y)) => {
                    let candidate = Bounds::new(point(px(x), px(y)), win_size);
                    let center = candidate.center();
                    if let Some(display) = cx
                        .displays()
                        .into_iter()
                        .find(|d| d.bounds().contains(&center))
                    {
                        (Some(display.id()), candidate)
                    } else {
                        (None, Bounds::centered(None, win_size, cx))
                    }
                }
                _ => (None, Bounds::centered(None, win_size, cx)),
            };
            let window_bounds = if saved.maximized {
                WindowBounds::Maximized(bounds)
            } else {
                WindowBounds::Windowed(bounds)
            };

            let options = WindowOptions {
                window_bounds: Some(window_bounds),
                display_id,
                window_min_size: Some(size(px(MIN_WINDOW_W), px(MIN_WINDOW_H))),
                window_decorations: Some(WindowDecorations::Client),
                app_id: Some("io.github.caocaochan.hanstat".to_owned()),
                titlebar: Some(TitlebarOptions {
                    title: Some("夜读".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(14.0), px(14.0))),
                }),
                ..Default::default()
            };

            let handle = cx
                .open_window(options, |window, cx| {
                    // Explicitly set the window title after creation so GPUI's X11 backend
                    // writes `_NET_WM_NAME` (`UTF8_STRING`) instead of only Latin-1 `WM_NAME`.
                    window.set_window_title("夜读");
                    let app_entity = cx.new(|cx| {
                        let mut app = YeduApp::new(initial_route, cx);
                        app.sync_system_appearance(window);
                        app.focus_handle.focus(window);
                        app.attach_window_observers(window, saved.maximized, cx);
                        app_icon::apply(window, app.store.settings.app_icon);
                        if app.route == app::Route::Comics {
                            app.enter_comics(cx);
                        }
                        if !files.is_empty() {
                            app.open_paths(files, cx);
                        }
                        app
                    });
                    let app_for_close = app_entity.clone();
                    // Persist window size, reading place, and live reading session on window close.
                    window.on_window_should_close(cx, move |window, cx| {
                        if app_for_close.read(cx).data_dir_moving.is_some() {
                            app_for_close.update(cx, |app, cx| {
                                app.push_toast(
                                    "Wait for the data folder move to finish before closing",
                                    cx,
                                );
                            });
                            return false;
                        }
                        persist_window_bounds(window);
                        app_for_close.update(cx, |app, _| {
                            app.tts.stop();
                            app.save_reading_position();
                            app.flush_reading_session();
                            app.flush_review();
                            if app.route == Route::Reader
                                && let Some(b) = &app.store.open_book
                            {
                                let (bid, sp) = (b.id.clone(), b.current_chapter as u32);
                                app.lt_on_reader_close(&bid, sp);
                            }
                        });
                        hanstat::reading_stats::flush();
                        hanstat::saver::flush();
                        hanstat::tts_core::local::shutdown();
                        hanstat::llm::shutdown();
                        hanstat::ocr::shutdown();
                        true
                    });
                    let app_for_quit = app_entity.clone();
                    // On macOS Cmd+Q / Dock Quit, `on_app_quit` fires even when window close doesn't.
                    cx.on_app_quit(move |cx| {
                        app_for_quit.update(cx, |app, _| {
                            app.tts.stop();
                            app.save_reading_position();
                            app.flush_reading_session();
                            app.flush_review();
                            if app.route == Route::Reader
                                && let Some(b) = &app.store.open_book
                            {
                                let (bid, sp) = (b.id.clone(), b.current_chapter as u32);
                                app.lt_on_reader_close(&bid, sp);
                            }
                        });
                        hanstat::reading_stats::flush();
                        hanstat::saver::flush();
                        hanstat::tts_core::local::shutdown();
                        hanstat::llm::shutdown();
                        hanstat::ocr::shutdown();
                        async {}
                    })
                    .detach();
                    app_entity
                })
                .expect("open 夜读 GPUI window");

            let _ = handle;
            cx.defer(|cx| {
                icons::register_literary_font(cx);
                // Pre-resolve the popup's CJK-native font face off the critical hover path so
                // even the very first dictionary lookup skips DirectWrite's cold font-face load (~5 ms).
                let mut f =
                    gpui::font(icons::popup_body_font(hanstat_reading_core::lang::Lang::Zh));
                f.fallbacks = Some(icons::popup_body_fallbacks(
                    hanstat_reading_core::lang::Lang::Zh,
                ));
                let _ = cx.text_system().resolve_font(&f);
            });
            #[cfg(target_os = "linux")]
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
    hanstat::reading_stats::flush();
    hanstat::saver::flush();
    hanstat::llm::shutdown();
    hanstat::ocr::shutdown();
    std::process::ExitCode::SUCCESS
}
