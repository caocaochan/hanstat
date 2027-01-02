//! Help is a layer above the current view. It never replaces the modal or lookup stack.
use super::*;
use crate::components::{compact_button, modal_frame, segmented_item, text_input};
use gpui::ScrollHandle;
use hanstat_reading_core::help::{Control, controls};

pub(super) struct Guide {
    input: Entity<TextInput>,
    focus: Option<FocusHandle>,
    topic: &'static str,
    group: &'static str,
    selected: Option<usize>,
    index: bool,
    query: String,
    results: Option<(String, ScrollHandle)>,
    scroll: ScrollHandle,
    cursor: Option<usize>,
}

fn catalog() -> &'static [Control] {
    controls(false)
}

#[test]
fn guide_covers_shortcut_actions() {
    for spec in SHORTCUT_SPECS {
        assert!(
            catalog().iter().any(|c| c.shortcut == spec.id),
            "{}",
            spec.id
        );
    }
    for c in catalog().iter().filter(|c| !c.shortcut.is_empty()) {
        assert!(
            matches!(c.shortcut, "path" | "stats" | "saved")
                || SHORTCUT_SPECS.iter().any(|s| s.id == c.shortcut),
            "{}",
            c.shortcut
        );
    }
}

fn topic_start(topic: &str) -> usize {
    catalog()
        .iter()
        .position(|c| c.topic == topic)
        .expect("guide topic")
}

impl YeduApp {
    pub(crate) fn guide_f1_available(&self) -> bool {
        !self
            .store
            .settings
            .shortcuts
            .values()
            .any(|s| s.eq_ignore_ascii_case("f1"))
    }

    fn guide_location(&self) -> (&'static str, Option<&'static str>) {
        use ActiveModal::*;
        if let Some(modal) = self.active_modal {
            return match modal {
                Settings => match self.settings_page {
                    SettingsPage::Dictionary => ("settings", Some("Dictionaries")),
                    SettingsPage::Anki => ("settings", Some("Anki")),
                    SettingsPage::Audio => ("read-aloud", Some("Voices")),
                    SettingsPage::Review => ("review", Some("Settings & statistics")),
                    SettingsPage::Storage | SettingsPage::About | SettingsPage::System => {
                        ("settings", Some("Storage & updates"))
                    }
                    SettingsPage::Path => ("library", Some("Reading Path")),
                    SettingsPage::Shortcuts => ("settings", None),
                    SettingsPage::Appearance => ("settings", Some("Appearance & setup")),
                    #[cfg(feature = "lastingtales")]
                    SettingsPage::LastingTales => ("sync", Some("LastingTales")),
                    _ => ("settings", Some("Reading & analysis")),
                },
                Vocabulary => ("vocabulary", None),
                Sync => ("sync", None),
                GoalEditor => ("progress", Some("Goals")),
                QuoteCard => ("reader", Some("Saved items")),
                BookReport => ("book-analysis", Some("Export")),
                BookAnalysisOptions => ("book-analysis", None),
                BookAudioDashboard | AudiobookExport => ("read-aloud", Some("Book audio")),
                VoiceDesigner => ("read-aloud", Some("Voices")),
                Catalogues | DuplicateBook | ComicEpub => ("library", Some("Import")),
                ReadingDates | EditBook | ReplaceFile | ResetBookConfirm => {
                    ("library", Some("Status & series"))
                }
                DeleteBooksConfirm => ("library", None),
                ComicDetails | RemoveComics => ("comics", None),
                SetupWizard | CustomThemeEditor => ("settings", Some("Appearance & setup")),
                SessionSummary | RemoveSessionConfirm => ("reader", Some("Session")),
                AnkiCardPreview => ("settings", Some("Anki")),
                WhatsNew | DeleteFileConfirm => ("settings", Some("Storage & updates")),
                CardEditor => ("review", Some("Editor & images")),
                CardImport => ("review", Some("Import")),
                CardTypography => ("review", Some("Settings & statistics")),
                ReviewChoose | ReviewCatchUp | ReviewPrepare => ("review", Some("Custom study")),
                CardDeck => ("review", None),
                #[cfg(feature = "lastingtales")]
                LastingTales => ("sync", Some("LastingTales")),
            };
        }
        if self.active_lookup.is_some() {
            return ("dictionary", None);
        }
        match self.route {
            Route::Home => ("home", None),
            Route::Library => ("library", None),
            Route::Book => ("book-analysis", None),
            Route::Progress => ("progress", None),
            Route::Review if self.studying() => ("review", Some("Study")),
            Route::Review => ("review", None),
            Route::Comics if self.comic.is_some() => ("comics", Some("Comic reader")),
            Route::Comics if self.web.section == crate::web_tab::Section::Web => {
                ("comics", Some("Web reader"))
            }
            Route::Comics if self.web.section == crate::web_tab::Section::Bilibili => {
                ("comics", Some("Bilibili Manga"))
            }
            Route::Comics => ("comics", None),
            Route::Reader if self.reader_tts_open => ("read-aloud", None),
            Route::Reader if self.reader_aa_open => ("reader", Some("Appearance")),
            Route::Reader if self.reader_stats_open => ("reader", Some("Session")),
            Route::Reader if self.reader_contents_open => ("reader", Some("Saved items")),
            Route::Reader if self.reader_layout == ReaderLayoutMode::VisualNovel => {
                ("reader", Some("Visual Novel"))
            }
            Route::Reader => ("reader", None),
        }
    }

    pub(crate) fn open_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (topic, group) = self.guide_location();
        let parent = cx.entity().downgrade();
        let input = cx.new(|cx| {
            TextInput::new("Search all categories  (Ctrl+F)", Some(Icon::Find), cx).on_change(
                move |text, _, cx| {
                    let _ = parent.update(cx, |app, cx| {
                        if let Some(g) = &mut app.guide {
                            g.query = text.to_owned();
                            g.cursor = None;
                            g.results = None;
                            g.scroll = ScrollHandle::new();
                            g.index = false;
                            cx.notify();
                        }
                    });
                },
            )
        });
        self.open_menu = None;
        self.reader_more_open = false;
        self.lookup_key_close.reset();
        self.suspend_popup_hover();
        let focus = window.focused(cx);
        self.focus_handle.focus(window);
        self.guide = Some(Guide {
            topic,
            group: group.unwrap_or(catalog()[topic_start(topic)].group),
            focus,
            input,
            selected: None,
            index: false,
            query: String::new(),
            results: None,
            scroll: ScrollHandle::new(),
            cursor: None,
        });
        cx.notify();
    }

    fn close_guide(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if let Some(g) = self.guide.take() {
            g.focus.as_ref().unwrap_or(&self.focus_handle).focus(win);
            cx.notify();
        }
    }

    fn guide_back(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = &mut self.guide else { return };
        if let Some((query, scroll)) = g.results.take() {
            g.query = query;
            g.scroll = scroll;
        } else if !g.query.is_empty() {
            g.query.clear();
            g.scroll = ScrollHandle::new();
        } else if g.index {
            g.index = false;
        } else {
            self.close_guide(win, cx);
            return;
        }
        g.cursor = None;
        g.input
            .update(cx, |input, _| input.set_value(g.query.clone()));
        cx.notify();
    }

    pub(super) fn guide_key(
        &mut self,
        ev: &KeyDownEvent,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(g) = &self.guide else { return };
        if g.input.read(cx).is_composing() {
            return;
        }
        let key = ev.keystroke.key.as_str();
        let editing = g.input.read(cx).is_focused(win);
        let cmd = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
        if key == "escape" {
            self.guide_back(win, cx);
            return;
        }
        if key == "f" && cmd {
            g.input.read(cx).focus(win);
            return;
        }
        if !matches!(key, "up" | "down" | "enter" | "tab" | "left" | "right")
            || (editing && matches!(key, "left" | "right"))
        {
            return;
        }
        let rows = g.rows(self);
        let g = self.guide.as_mut().unwrap();
        if key == "tab" || (!editing && matches!(key, "left" | "right")) {
            let mut tabs = Vec::new();
            for (i, c) in catalog().iter().enumerate() {
                let relevant = if key == "tab" {
                    i == 0 || c.topic != catalog()[i - 1].topic
                } else {
                    c.topic == g.topic && (i == 0 || c.group != catalog()[i - 1].group)
                };
                if relevant {
                    tabs.push(i)
                }
            }
            let here = tabs
                .iter()
                .position(|i| {
                    let c = &catalog()[*i];
                    c.topic == g.topic && (key == "tab" || c.group == g.group)
                })
                .unwrap_or(0);
            let prev = key == "left" || ev.keystroke.modifiers.shift;
            let next = (here + if prev { tabs.len() - 1 } else { 1 }) % tabs.len();
            g.choose(tabs[next], false, cx);
            self.focus_handle.focus(win);
        } else if !rows.is_empty() {
            let pos = g.cursor.and_then(|id| rows.iter().position(|i| *i == id));
            let next = match key {
                "up" => pos.map_or(rows.len() - 1, |i| i.saturating_sub(1)),
                "down" => pos.map_or(0, |i| (i + 1).min(rows.len() - 1)),
                _ => pos.unwrap_or_default(),
            };
            let id = rows[next];
            if key == "enter" {
                g.choose(id, true, cx);
                self.focus_handle.focus(win);
            } else {
                g.cursor = Some(id);
                g.scroll.scroll_to_item(next);
            }
        }
        cx.notify();
    }
}

impl Guide {
    fn rows(&self, app: &YeduApp) -> Vec<usize> {
        if !self.query.trim().is_empty() {
            return hanstat_reading_core::help::search(false, &self.query, |key| {
                app.shortcut_combo(key)
            });
        }
        catalog()
            .iter()
            .enumerate()
            .filter_map(|(i, c)| (self.topic == c.topic && self.group == c.group).then_some(i))
            .collect()
    }

    fn choose(&mut self, id: usize, expand: bool, cx: &mut Context<YeduApp>) {
        let c = &catalog()[id];
        let hit = !self.query.trim().is_empty() && expand;
        if hit {
            self.results = Some((self.query.clone(), self.scroll.clone()));
        } else if !expand {
            self.results = None;
        }
        if !self.query.is_empty() {
            self.query.clear();
            self.input.update(cx, |t, _| t.set_value(""));
        }
        if hit || !expand || self.group != c.group || self.topic != c.topic {
            self.scroll = ScrollHandle::new();
        }
        self.topic = c.topic;
        self.group = c.group;
        self.index = false;
        self.cursor = expand.then_some(id);
        self.selected = (expand && (hit || self.selected != Some(id))).then_some(id);
        if expand {
            let row = catalog()[..id]
                .iter()
                .rev()
                .take_while(|x| x.topic == c.topic && x.group == c.group)
                .count();
            self.scroll.scroll_to_item(row);
        }
        cx.notify();
    }
    fn sample(&self, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
        let pick = |key: &str, cx: &mut Context<YeduApp>| {
            let id = catalog()
                .iter()
                .position(|c| {
                    c.topic == "dictionary" && c.icons.split_whitespace().next() == Some(key)
                })
                .unwrap();
            let c = &catalog()[id];
            let on = self.selected == Some(id);
            let fg = if on { th.mauve_ink } else { th.text };
            div()
                .id(("guide-example", id))
                .flex()
                .items_center()
                .justify_center()
                .rounded(th.sz(6.))
                .cursor_pointer()
                .px(th.sz(6.))
                .h(th.sz(29.))
                .hover(|d| d.bg(th.hover_fill))
                .when(on, |d| {
                    d.bg(with_alpha(th.mauve, 0.14))
                        .border_1()
                        .border_color(th.mauve_ink)
                })
                .tooltip(tip(format!("Explain {}", c.label), th.dark))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if let Some(g) = &mut app.guide {
                        g.selected = None;
                        g.choose(id, true, cx)
                    }
                }))
                .when_else(
                    key == "-",
                    |d| d.text_size(th.sz(12.)).child(c.label),
                    |d| {
                        d.child(icon(
                            Icon::named(key),
                            if c.group == "Word actions" { 18. } else { 14. },
                            on,
                            fg,
                        ))
                    },
                )
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .rounded(th.sz(12.))
            .bg(th.mantle)
            .border_1()
            .border_color(th.hairline)
            .px(th.sz(10.))
            .py(th.sz(5.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .border_b_1()
                    .border_color(th.hairline)
                    .pb(th.sz(3.))
                    .children(["replay", "pause", "next", "-"].map(|k| pick(k, cx)))
                    .child(div().flex_1())
                    .children(["help", "settings", "close"].map(|k| pick(k, cx))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .py(th.sz(6.))
                    .px(th.sz(5.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(
                                div()
                                    .text_color(th.mauve_ink)
                                    .text_size(th.sz(12.))
                                    .child("yuè guāng"),
                            )
                            .child(div().text_size(th.sz(25.)).child("月光")),
                    )
                    .child(
                        div().flex().flex_wrap().gap(th.sz(5.)).children(
                            [
                                "known-word",
                                "proper-name",
                                "save-word",
                                "word-history",
                                "add-card",
                            ]
                            .map(|k| pick(k, cx)),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pl(th.sz(5.))
                    .text_color(th.subtext1)
                    .text_size(th.sz(13.))
                    .child("moonlight")
                    .child(pick("resize", cx)),
            )
    }

    pub(super) fn render(
        &self,
        app: &YeduApp,
        win: &Window,
        cx: &mut Context<YeduApp>,
    ) -> impl IntoElement {
        let th = app.theme();
        let narrow = f32::from(win.viewport_size().width) < 660. * th.ui_scale;
        let index = self.index && narrow;
        let searching = !self.query.trim().is_empty();
        let hover = th.hover_fill;
        let rows = self.rows(app);
        let select = |id, expand| {
            move |app: &mut YeduApp,
                  _: &gpui::ClickEvent,
                  win: &mut Window,
                  cx: &mut Context<YeduApp>| {
                if let Some(g) = &mut app.guide {
                    g.choose(id, expand, cx)
                }
                app.focus_handle.focus(win);
            }
        };
        let mut rail = div()
            .id("guide-rail")
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(th.mantle)
            .border_r_1()
            .border_color(th.hairline)
            .p(th.sz(10.))
            .overflow_y_scroll()
            .when_else(narrow, |d| d.w_full(), |d| d.w(th.sz(203.)));
        let mut groups = div().flex_none().flex().flex_wrap().gap(th.sz(4.));
        for (id, c) in catalog().iter().enumerate() {
            let prev = id.checked_sub(1).map(|i| &catalog()[i]);
            if prev.is_none_or(|p| p.section != c.section) {
                rail = rail.child(
                    div()
                        .flex_none()
                        .px(th.sz(10.))
                        .pt(th.sz(13.))
                        .pb(th.sz(5.))
                        .text_color(th.muted)
                        .text_size(th.sz(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(c.section.to_uppercase()),
                );
            }
            let current = c.topic == self.topic;
            if prev.is_none_or(|p| p.topic != c.topic) {
                let active = current && !searching;
                let fg = if active { th.mauve_ink } else { th.subtext1 };
                rail = rail.child(
                    div()
                        .id(("guide-nav", id))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(th.sz(9.))
                        .rounded(th.sz(7.))
                        .text_color(fg)
                        .text_size(th.sz(13.))
                        .px(th.sz(10.))
                        .py(th.sz(9.))
                        .cursor_pointer()
                        .hover(move |d| d.bg(hover))
                        .when(active, |d| {
                            d.bg(with_alpha(th.mauve, 0.14))
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .on_click(cx.listener(select(id, false)))
                        .child(icon(Icon::named(c.topic), 16., active, fg))
                        .child(c.category),
                );
            }
            if current && prev.is_none_or(|p| p.group != c.group || p.topic != c.topic) {
                groups = groups.child(
                    segmented_item(("guide-group", id), c.group, self.group == c.group, &th)
                        .on_click(cx.listener(select(id, false))),
                );
            }
        }
        let mut header = div().flex().items_center().gap(th.sz(6.));
        if !narrow {
            header = header.child(div().w(th.sz(270.)).child(text_input(
                &self.input,
                &th,
                win,
                cx,
            )));
        }
        header = header.child(
            icon_button("guide-close", Icon::Close, false, None, &th)
                .tooltip(tip("Close help", th.dark))
                .on_click(cx.listener(|app, _, win, cx| app.close_guide(win, cx))),
        );
        let mut content = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .p(th.sz(if narrow { 10. } else { 20. }))
            .gap(th.sz(10.));
        if narrow {
            content = content.child(
                div()
                    .flex_none()
                    .child(text_input(&self.input, &th, win, cx)),
            );
        }
        if self.results.is_some() {
            content = content.child(
                div().flex_none().flex().child(
                    compact_button(
                        "guide-back",
                        "Back to results",
                        Some(Icon::Back),
                        None,
                        false,
                        false,
                        &th,
                    )
                    .on_click(cx.listener(|app, _, win, cx| app.guide_back(win, cx))),
                ),
            );
        }
        let title = if searching {
            format!("Search results ({})", rows.len())
        } else {
            catalog()[topic_start(self.topic)].category.into()
        };
        content = content.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_between()
                .flex_wrap()
                .child(
                    div()
                        .text_size(th.sz(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .when(narrow, |d| {
                    d.child(
                        segmented_item("guide-index", "Categories", false, &th).on_click(
                            cx.listener(|app, _, _, cx| {
                                if let Some(g) = &mut app.guide {
                                    g.index = true;
                                    cx.notify()
                                }
                            }),
                        ),
                    )
                }),
        );
        if !searching {
            if self.topic == "dictionary"
                && f32::from(win.viewport_size().height) > 505. * th.ui_scale
            {
                content = content
                    .child(
                        div()
                            .flex_none()
                            .text_color(th.muted)
                            .text_size(th.sz(13.))
                            .child("Select an icon in the example to see what it does."),
                    )
                    .child(self.sample(&th, cx));
            }
            content = content.child(groups);
        }
        if rows.is_empty() {
            content = content.child(
                div()
                    .text_color(th.subtext1)
                    .child("No matches. Try an action like “save” or a shape like “clock”."),
            );
        }
        let mut list = div()
            .id("guide-list")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        for id in rows {
            let c = &catalog()[id];
            let expanded = self.selected == Some(id) && !searching;
            let fg = if expanded { th.mauve_ink } else { th.text };
            let key = app.shortcut_combo(c.shortcut);
            let mut row = div()
                .id(("guide-row", id))
                .flex_none()
                .flex()
                .gap(th.sz(10.))
                .items_start()
                .p(th.sz(10.))
                .cursor_pointer()
                .border_b_1()
                .border_color(th.hairline)
                .when(self.cursor == Some(id), |d| {
                    d.border_l_2().border_color(th.mauve_ink)
                })
                .when(expanded, |d| {
                    d.bg(with_alpha(th.mauve, 0.1)).rounded(th.sz(8.))
                })
                .hover(move |d| d.bg(hover))
                .on_click(cx.listener(select(id, true)));
            if c.icons != "-" {
                row = row.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(th.sz(4.))
                        .pt(th.sz(2.))
                        .children(c.icons.split_whitespace().map(|name| match name {
                            "anki-logo" => crate::icons::anki_icon(18., fg),
                            #[cfg(feature = "lastingtales")]
                            "lastingtales-logo" => crate::lastingtales::lt_icon(18., fg),
                            #[cfg(not(feature = "lastingtales"))]
                            "lastingtales-logo" => icon(Icon::Account, 18., expanded, fg),
                            _ => icon(Icon::named(name), 18., expanded, fg),
                        })),
                );
            }
            let text = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(th.sz(3.))
                .when(searching, |d| {
                    d.child(
                        div()
                            .text_color(th.mauve_ink)
                            .text_size(th.sz(11.))
                            .child(format!("{}  ›  {}", c.category, c.group)),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(th.sz(8.))
                        .child(
                            div()
                                .text_color(fg)
                                .text_size(th.sz(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(c.label),
                        )
                        .when(!key.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(th.sz(11.))
                                    .px(th.sz(5.))
                                    .rounded(th.sz(4.))
                                    .border_1()
                                    .border_color(th.hairline)
                                    .text_color(th.subtext1)
                                    .child(key),
                            )
                        }),
                )
                .child(
                    div()
                        .text_color(th.subtext1)
                        .text_size(th.sz(13.))
                        .child(c.effect),
                )
                .when(expanded && !c.detail.is_empty(), |d| {
                    d.child(
                        div()
                            .mt(th.sz(3.))
                            .text_color(th.mauve_ink)
                            .text_size(th.sz(13.))
                            .child(c.detail),
                    )
                });
            list = list.child(
                row.child(text)
                    .when(searching || !c.detail.is_empty(), |d| {
                        d.child(icon(
                            if searching {
                                Icon::Next
                            } else if expanded {
                                Icon::Collapse
                            } else {
                                Icon::Expand
                            },
                            14.,
                            false,
                            th.muted,
                        ))
                    }),
            );
        }
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .when(!narrow || index, |d| d.child(rail))
            .when(!index, |d| d.child(content.child(list)));
        let raw_frame = modal_frame(
            850.,
            Some(742.),
            "Icons & buttons",
            None,
            header.into_any_element(),
            body.into_any_element(),
            None,
            &th,
        );
        let (frame, anchored_pos) = crate::views::modals::apply_modal_resize(
            raw_frame,
            crate::app::ResizableModal::ControlGuide,
            app,
            win,
            &th,
            cx,
        );
        let frame = frame
            .when_some(anchored_pos, |d, [x, y]| {
                d.absolute().left(th.sz(x)).top(th.sz(y))
            })
            .id("guide-frame")
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation());
        crate::views::modals::bind_modal_resize_scrim(
            div()
                .id("guide-overlay")
                .absolute()
                .inset_0()
                .occlude()
                .bg(th.scrim)
                .flex()
                .items_center()
                .justify_center()
                .p(th.sz(if narrow { 6. } else { 18. })),
            app,
            cx,
        )
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, _| {
                this.modal_scrim_down = this.modal_resize_drag.is_none();
            }),
        )
        .on_click(cx.listener(|app, _, win, cx| {
            if std::mem::take(&mut app.modal_scrim_down) {
                app.reset_modal_pos(crate::app::ResizableModal::ControlGuide);
                app.close_guide(win, cx);
            }
        }))
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(crate::views::web::lies_above(app, 0.))
        .child(frame)
    }
}
