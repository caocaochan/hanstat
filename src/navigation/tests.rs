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

fn install_test_fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    if let Some(prop) = defs.families.get(&egui::FontFamily::Proportional).cloned() {
        defs.families
            .insert(egui::FontFamily::Name(palette::BOLD.into()), prop);
    }
    icons::install(&mut defs);
    reader::fonts::set_base(defs.clone());
    ctx.set_fonts(defs);
    palette::install(ctx);
}

#[test]
fn category_menu_widens_with_ui_text_scale_without_wrapping() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    install_test_fonts(&ctx);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 740.0));

    let measure =
        |scale: f32, pages: &[(usize, &'static str)]| -> (f32, Vec<(&'static str, f32)>, f32) {
            reader::fonts::set_text_scale(&ctx, scale);
            let mut current = 0usize;
            let mut content_left = 0.0_f32;
            let mut line_h = 0.0_f32;
            let mut heights = Vec::new();
            let mut out = egui::FullOutput::default();
            for _ in 0..4 {
                out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            category(ui, &mut current, pages);
                            content_left = ui.available_rect_before_wrap().left();
                            line_h = ui.text_style_height(&egui::TextStyle::Button);
                        });
                    },
                );
                out.textures_delta.clear();
            }
            let mut by_label = HashMap::<String, f32>::new();
            if let Some(update) = out.platform_output.accesskit_update {
                for (_, node) in update.nodes {
                    if let (Some(label), Some(bounds)) = (node.label(), node.bounds()) {
                        by_label.insert(label.to_owned(), (bounds.y1 - bounds.y0) as f32);
                    }
                }
            }
            for &(_, label) in pages {
                let h = *by_label
                    .get(label)
                    .unwrap_or_else(|| panic!("missing menu item {label:?} at scale {scale}"));
                heights.push((label, h));
            }
            (content_left, heights, line_h)
        };

    let pref_pages: Vec<(usize, &'static str)> = Preferences::PAGES
        .iter()
        .enumerate()
        .map(|(i, &(_, l))| (i, l))
        .collect();
    let vocab_pages: Vec<(usize, &'static str)> = Vocabulary::PAGES
        .iter()
        .enumerate()
        .map(|(i, &(_, l))| (i, l))
        .collect();

    for pages in [&pref_pages[..], &vocab_pages[..]] {
        let (left_100, heights_100, line_100) = measure(1.0, pages);
        for (label, h) in &heights_100 {
            assert!(
                *h < line_100 * 1.75,
                "wrapped at 100%: {label:?} height {h:.1} vs line {line_100:.1}"
            );
        }

        let (left_150, heights_150, line_150) = measure(1.5, pages);
        assert!(
            left_150 > left_100 + 20.0,
            "left menu did not widen at 150%: left_100={left_100:.1}, left_150={left_150:.1}"
        );
        for (label, h) in &heights_150 {
            assert!(
                *h < line_150 * 1.75,
                "wrapped at 150%: {label:?} height {h:.1} vs line {line_150:.1}"
            );
        }

        let (left_back, _, _) = measure(1.0, pages);
        assert!(
            (left_back - left_100).abs() < 1.0,
            "left menu did not shrink back at 100%: left_100={left_100:.1}, left_back={left_back:.1}"
        );
    }
}

#[test]
fn ui_text_slider_does_not_snap_on_release() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    install_test_fonts(&ctx);
    reader::fonts::set_text_scale(&ctx, 1.0);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 740.0));
    let mut app = App {
        settings_window: true,
        preferences: Preferences::Appearance,
        ..Default::default()
    };
    let mut time = 0.0;

    let mut step = |app: &mut App, events: Vec<egui::Event>| -> egui::FullOutput {
        time += 0.05;
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                app.apply_pointer_drafts(ui.ctx());
                app.settings_window(ui.ctx());
            },
        );
        out.textures_delta.clear();
        out
    };

    let find_slider = |out: &egui::FullOutput| -> egui::Rect {
        let update = out
            .platform_output
            .accesskit_update
            .as_ref()
            .expect("accesskit update");
        for (_, node) in &update.nodes {
            if node.role() == egui::accesskit::Role::Slider
                && let Some(b) = node.bounds()
            {
                return egui::Rect::from_min_max(
                    egui::pos2(b.x0 as f32, b.y0 as f32),
                    egui::pos2(b.x1 as f32, b.y1 as f32),
                );
            }
        }
        panic!("UI font size slider not found in Settings -> Appearance");
    };

    let mut out = egui::FullOutput::default();
    for _ in 0..4 {
        out = step(&mut app, vec![]);
    }

    // Drag up to 150%, then down to 75%, then to ~125%: the value chosen
    // while dragging must survive mouse release without snapping elsewhere.
    for target_frac in [1.0_f32, 0.0_f32, 0.67_f32] {
        let slider = find_slider(&out);
        let start = slider.center();
        let target = egui::pos2(
            egui::lerp(slider.left() + 6.0..=slider.right() - 6.0, target_frac),
            slider.center().y,
        );

        step(&mut app, vec![egui::Event::PointerMoved(start)]);
        step(
            &mut app,
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        step(&mut app, vec![egui::Event::PointerMoved(target)]);
        let dragged = app
            .ui_text_draft
            .expect("dragging the slider sets ui_text_draft");

        // Release frame: must NOT snap the slider under the pointer.
        let release_out = step(
            &mut app,
            vec![
                egui::Event::PointerMoved(target),
                egui::Event::PointerButton {
                    pos: target,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(
            release_out
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "release frame must schedule a repaint to apply the draft scale"
        );

        // Post-release frames: draft is applied and stays equal to `dragged`.
        step(&mut app, vec![]);
        out = step(&mut app, vec![]);
        assert_eq!(app.ui_text_draft, None);
        assert!(
            (app.settings.text_scale() - dragged).abs() < 1e-4,
            "slider snapped on release: dragged={dragged}, applied={}",
            app.settings.text_scale()
        );
    }
    reader::fonts::set_text_scale(&ctx, 1.0);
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
