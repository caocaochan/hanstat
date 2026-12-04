use super::*;

#[test]
fn vocabulary_overlap_counts_distinct_words_after_exclusions() {
    let mut settings = known::Settings {
        marked: vec!["朋友".into(), "小说".into()],
        across: vec!["朋友".into(), "小说".into(), "明天".into()],
        taken_back: vec!["小说".into()],
        ..Default::default()
    };
    let mut base = anki::Knowledge::empty(false);
    base.words.insert("朋友".into(), Status::Young);
    let merged = settings.apply(Some(&base), false);
    let b = Breakdown::count(&settings, merged.as_ref());
    assert_eq!(b.sources, [1, 0, 0, 2, 2]);
    assert_eq!((b.words, b.shared), (3, 1));
    settings.unknown.push("朋友".into());
    let merged = settings.apply(Some(&base), false);
    assert_eq!(Breakdown::count(&settings, merged.as_ref()).shared, 0);
}

#[test]
fn book_details_belong_to_visible_tabs() {
    assert_eq!(TABS.len(), 5);
    for (tab, _) in TABS {
        assert!(tab.parent() == tab);
    }
    assert!(Tab::Notes.parent() == Tab::Overview);
    assert!(Tab::ReadWords.parent() == Tab::Words);
}

#[test]
fn navigation_destinations_are_stable() {
    let ctx = egui::Context::default();
    let mut app = App::default();
    for _ in 0..2 {
        app.run_action(Action::Library, &ctx);
        assert!(app.show_history);
    }
    app.run_action(Action::Home, &ctx);
    assert!(app.on_home());
    app.run_action(Action::ReadWords, &ctx);
    assert!(app.on_home() && app.known.window);
    assert_eq!(app.vocabulary, Vocabulary::Learned);
    assert_eq!(app.read_words.scope, Some(read_words::Scope::All));
    app.run_action(Action::ForcedWords, &ctx);
    assert!(app.known.window);
    assert_eq!(app.vocabulary, Vocabulary::Names);
    app.reading_activity();
    assert!(app.show_history && app.history_tab == HistTab::Stats);
    assert_eq!(app.statistics, Statistics::Reading);
}

/// Optional off-screen review. Run with an isolated data directory and HANSTAT_UI_OUT.
#[test]
#[ignore]
fn render_navigation() {
    let dir = PathBuf::from(std::env::var_os("HANSTAT_UI_OUT").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    for width in [1100, 580] {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        palette::install(&ctx);
        let mut screen = crate::raster::Screen::new();
        let size = egui::vec2(width as f32, 740.0);
        let mut app = App::default();
        let mut time = 0.0;
        let mut render = |app: &mut App, name: String| {
            for i in 0..5 {
                time += 0.1;
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        time: Some(time),
                        ..Default::default()
                    },
                    |ui| {
                        app.toolbar(ui);
                        egui::CentralPanel::default().show(ui, |ui| {
                            if app.show_history {
                                app.history_view(ui, &ctx);
                            } else {
                                palette::tabs(ui, &mut app.tab, TABS, 15.0, |_, _| {});
                                app.overview(ui);
                            }
                        });
                        if app.settings_window {
                            app.settings_window(&ctx);
                        }
                        if app.known.window {
                            app.known_window(&ctx);
                        }
                    },
                );
                screen.absorb(&mut out);
                if i == 4 {
                    screen
                        .picture(&ctx, &mut out, size)
                        .write_png(&dir.join(format!("{width}-{name}.png")))
                        .unwrap();
                }
            }
        };
        app.show_history = true;
        render(&mut app, "Library".into());
        app.settings_window = true;
        for &(page, _) in Preferences::PAGES {
            app.preferences = page;
            render(&mut app, format!("{page:?}"));
        }
        app.settings_window = false;
        app.known.window = true;
        // Words looked up in the reader, for the Looked up page.
        for (w, n) in [("踌躇", 5), ("黯然", 3), ("蹙眉", 4), ("高兴", 1)] {
            for i in 0..n {
                crate::reading_stats::looked_up(w, "ui-test", 1_800_000_000 + i * 7200, false);
            }
        }
        for &(page, _) in Vocabulary::PAGES {
            app.vocabulary = page;
            render(&mut app, format!("Vocabulary-{page:?}"));
        }
        app.known.window = false;
        app.show_history = false;
        app.home = false;
        let path = dir.join("春天.txt");
        std::fs::write(
            &path,
            format!("第一章 开头\n\n{}", "春天到了。花朵盛开。".repeat(400)),
        )
        .unwrap();
        let sample =
            profile::analyse_file(&path, SegmenterKind::Jieba, None, &[], &[], None, false)
                .unwrap();
        app.path = Some(path);
        app.included = vec![true; sample.report.sections.len()];
        app.book = Some(Arc::new(sample.book));
        app.report = Some(sample.report);
        render(&mut app, "Book".into());
        app.package_dialog = true;
        render(&mut app, "Package".into());
    }
}
