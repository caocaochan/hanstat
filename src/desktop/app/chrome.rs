//! The window: toolbar, menus, status bar, notifications.

use super::*;

/// What the Undo of a toast takes back.
#[derive(Clone)]
enum ToastUndo {
    Card(popup_cards::AddedCard),
    Edit(edit_book::EditUndo),
}

impl YeduApp {
    pub fn begin_lib_col_resize(&mut self, drag: LibColResizeDrag, cx: &mut Context<Self>) {
        self.lib_col_resize_drag = Some(drag);
        cx.notify();
    }

    pub fn update_lib_col_resize(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.lib_col_resize_drag.is_some() && ev.pressed_button != Some(MouseButton::Left) {
            self.finish_lib_col_resize(cx);
            return;
        }
        if let Some(drag) = &mut self.lib_col_resize_drag {
            let scale = self.store.settings.text_scale().max(0.5);
            let dx_base = (f32::from(ev.position.x) - drag.start_mouse_x) / scale;
            let next_w = (drag.start_width + dx_base)
                .clamp(drag.min_width, drag.max_width)
                .round();
            let cur_w = self.store.columns.widths.get(&drag.col).copied();
            if cur_w != Some(next_w) {
                self.store.columns.widths.insert(drag.col, next_w);
                drag.moved = true;
                cx.notify();
            }
        }
    }

    pub fn finish_lib_col_resize(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.lib_col_resize_drag.take() {
            if drag.moved {
                let _ = self.store.columns.save();
                touch_sync_settings(&["column_layout"]);
            }
            cx.notify();
        }
    }

    pub fn modal_min_size(modal: ResizableModal) -> [f32; 2] {
        match modal {
            ResizableModal::Settings => [660.0, 460.0],
            ResizableModal::CardTypography => [720.0, 520.0],
        }
    }

    /// Logical `[left, top, width, height]` (before `ui_scale`) clamped inside the
    /// viewport margins. Centered when `pos` is `None`; otherwise anchored at `pos`.
    pub fn modal_rect(&self, modal: ResizableModal, window: &Window, ui_scale: f32) -> [f32; 4] {
        let scale = ui_scale.max(0.5);
        let vp = window.viewport_size();
        let vp_w = f32::from(vp.width) / scale;
        let vp_h = f32::from(vp.height) / scale;
        let margin = 24.0 / scale;
        let avail_w = (vp_w - 2.0 * margin).max(360.0);
        let avail_h = (vp_h - 2.0 * margin).max(320.0);
        let [min_w, min_h] = Self::modal_min_size(modal);
        let place = match modal {
            ResizableModal::Settings => self.settings_modal,
            ResizableModal::CardTypography => self.typo_modal,
        };
        let w = place.size[0].clamp(min_w.min(avail_w), avail_w);
        let h = place.size[1].clamp(min_h.min(avail_h), avail_h);
        let max_x = (vp_w - margin - w).max(margin);
        let max_y = (vp_h - margin - h).max(margin);
        let [x, y] = match place.pos {
            Some([px_x, px_y]) => [px_x.clamp(margin, max_x), px_y.clamp(margin, max_y)],
            None => [
                ((vp_w - w) * 0.5).clamp(margin, max_x),
                ((vp_h - h) * 0.5).clamp(margin, max_y),
            ],
        };
        [x, y, w, h]
    }

    pub fn modal_size(&self, modal: ResizableModal, window: &Window, ui_scale: f32) -> [f32; 2] {
        let [_, _, w, h] = self.modal_rect(modal, window, ui_scale);
        [w, h]
    }

    pub fn begin_modal_resize(&mut self, drag: ModalResizeDrag, cx: &mut Context<Self>) {
        self.modal_resize_drag = Some(drag);
        self.modal_resize_just_finished = false;
        cx.notify();
    }

    pub fn update_modal_resize(
        &mut self,
        ev: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_resize_drag.is_some() && ev.pressed_button != Some(MouseButton::Left) {
            self.finish_modal_resize(cx);
            return;
        }
        let Some(mut drag) = self.modal_resize_drag else {
            return;
        };
        let scale = self.store.settings.text_scale().max(0.5);
        let vp = window.viewport_size();
        let vp_w = f32::from(vp.width) / scale;
        let vp_h = f32::from(vp.height) / scale;
        let margin = 24.0 / scale;
        let dx = (f32::from(ev.position.x) - f32::from(drag.start_mouse.x)) / scale;
        let dy = (f32::from(ev.position.y) - f32::from(drag.start_mouse.y)) / scale;

        let [l0, t0, w0, h0] = drag.start_rect;
        let r0 = l0 + w0;
        let b0 = t0 + h0;
        let avail_w = (vp_w - 2.0 * margin).max(360.0);
        let avail_h = (vp_h - 2.0 * margin).max(320.0);
        let min_w = drag.min_size[0].min(avail_w);
        let min_h = drag.min_size[1].min(avail_h);

        let (next_l, next_t, next_w, next_h) = if drag.edges.moving {
            let max_l = (vp_w - margin - w0).max(margin);
            let max_t = (vp_h - margin - h0).max(margin);
            (
                (l0 + dx).clamp(margin, max_l),
                (t0 + dy).clamp(margin, max_t),
                w0,
                h0,
            )
        } else {
            // Anchor the opposite edge so dragging any edge/corner moves only that edge 1:1.
            let (nl, nw) = if drag.edges.right {
                let max_w = (vp_w - margin - l0).max(min_w);
                (l0, (w0 + dx).clamp(min_w, max_w))
            } else if drag.edges.left {
                let max_w = (r0 - margin).max(min_w);
                let w = (w0 - dx).clamp(min_w, max_w);
                (r0 - w, w)
            } else {
                (l0, w0)
            };

            let (nt, nh) = if drag.edges.bottom {
                let max_h = (vp_h - margin - t0).max(min_h);
                (t0, (h0 + dy).clamp(min_h, max_h))
            } else if drag.edges.top {
                let max_h = (b0 - margin).max(min_h);
                let h = (h0 - dy).clamp(min_h, max_h);
                (b0 - h, h)
            } else {
                (t0, h0)
            };
            (nl, nt, nw, nh)
        };

        let next_pos = [next_l.round(), next_t.round()];
        let next_size = [next_w.round(), next_h.round()];

        let slot = match drag.modal {
            ResizableModal::Settings => &mut self.settings_modal,
            ResizableModal::CardTypography => &mut self.typo_modal,
        };
        if slot.size != next_size || slot.pos != Some(next_pos) {
            slot.size = next_size;
            slot.pos = Some(next_pos);
            drag.moved = true;
            self.modal_resize_drag = Some(drag);
            cx.notify();
        }
    }

    pub fn finish_modal_resize(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.modal_resize_drag.take() {
            if drag.moved {
                self.modal_resize_just_finished = true;
            }
            cx.notify();
        }
    }

    pub fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::store::persist_window_bounds(window);
        self.tts.stop();
        self.save_reading_position();
        if let Some(save) = self.comic_place() {
            save();
        }
        self.save_comic_clock();
        self.flush_reading_session();
        self.flush_review();
        hanstat::reading_stats::flush();
        hanstat::saver::flush();
        hanstat::tts_core::local::shutdown();
        hanstat::llm::shutdown();
        hanstat::ocr::shutdown();
        window.remove_window();
        if cfg!(target_os = "linux") {
            cx.quit();
        }
    }

    pub fn push_toast(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.push_toast_for(msg, 4, None, cx);
    }

    pub fn push_toast_for(
        &mut self,
        msg: impl Into<String>,
        secs: u64,
        reminder_kind: Option<hanstat_reading_core::reminders::Kind>,
        cx: &mut Context<Self>,
    ) {
        self.toast = Some(AppToast {
            msg: msg.into(),
            until: Instant::now() + Duration::from_secs(secs.max(1)),
            reminder_kind,
            card: None,
            edit: None,
        });
        cx.notify();
    }

    pub(super) fn render_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let th = self.theme();
        let has_book = self.store.open_book.is_some();
        let last_book_id = self.store.hero_book().map(|b| b.id.clone());
        let left_inset = if cfg!(target_os = "macos") && !window.is_fullscreen() {
            76.0
        } else {
            12.0
        };

        let linux_csd = cfg!(target_os = "linux")
            && matches!(window.window_decorations(), Decorations::Client { .. });

        let mut bar = div()
            .w_full()
            .h(th.sz(44.0))
            .pl(px(left_inset))
            .pr(if cfg!(windows) || linux_csd {
                px(0.0)
            } else {
                px(12.0)
            })
            .bg(th.crust)
            .border_b_1()
            .border_color(th.hairline)
            .flex()
            .items_center()
            .justify_between();

        // Keep the caption controls reachable even at the minimum window width.
        let comics = self.store.settings.comics;
        let review = self.store.settings.review;
        let more = if comics { 90.0 } else { 0.0 } + if review { 120.0 } else { 0.0 };
        let short_nav = window.viewport_size().width < th.sz(970.0 + more);
        let short_actions = window.viewport_size().width < th.sz(1120.0 + more);
        let left = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                compact_button(
                    "nav-home",
                    if short_nav { "" } else { "Home" },
                    Some(Icon::Home),
                    None,
                    self.route == Route::Home,
                    false,
                    &th,
                )
                .tooltip(tip("Home dashboard — continue reading, today's goal & activity (Ctrl+1)", th.dark))
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Home, cx))),
            )
            .child(
                compact_button(
                    "nav-library",
                    if short_nav { "" } else { "Library" },
                    Some(Icon::Library),
                    None,
                    self.route == Route::Library,
                    false,
                    &th,
                )
                .tooltip(tip("Library — Books, Reading Path & full Statistics (Ctrl+2)", th.dark))
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Library, cx))),
            )
            .when(review, |d| d.child({
                let waiting = self.review_waiting();
                let about = if waiting == 0 {
                    "Review — flashcards (Ctrl+6)".to_owned()
                } else {
                    format!("Review — {} wait (Ctrl+6)", crate::views::review::today::many(waiting, "card"))
                };
                compact_button(
                    "nav-review",
                    if short_nav { "" } else { "Review" },
                    Some(Icon::Review),
                    None,
                    self.route == Route::Review,
                    false,
                    &th,
                )
                .when(waiting > 0, |b| b.child(crate::views::review::today::badge(waiting, &th)))
                .tooltip(tip(about, th.dark))
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Review, cx)))
            }))
            .child(
                compact_button(
                    "nav-progress",
                    if short_nav { "" } else { "Progress" },
                    Some(Icon::Progress),
                    None,
                    self.route == Route::Progress,
                    false,
                    &th,
                )
                .tooltip(tip("Progress · Ctrl+Shift+P · F6 for a text summary", th.dark))
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Progress, cx))),
            )
            .child(
                compact_button(
                    "nav-book",
                    if short_nav { "" } else { "Book" },
                    Some(Icon::BookAnalysis),
                    None,
                    self.route == Route::Book,
                    !has_book,
                    &th,
                )
                .tooltip(tip(
                    if has_book {
                        "Vocabulary analysis & word list for the open book (Ctrl+3)"
                    } else {
                        "Open a book from Library to inspect its vocabulary analysis"
                    },
                    th.dark,
                ))
                .when(has_book, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Book, cx)))
                }),
            )
            .child(
                compact_button(
                    "nav-reader",
                    if short_nav { "" } else { "Reader" },
                    Some(Icon::Reader),
                    None,
                    self.route == Route::Reader,
                    !has_book && last_book_id.is_none(),
                    &th,
                )
                .tooltip(tip("Open the built-in EPUB/TXT Reader with dictionary lookup & Read aloud (Ctrl+4)", th.dark))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.store.open_book.is_some() {
                        this.navigate(Route::Reader, cx);
                    } else if let Some(id) = &last_book_id {
                        this.open_book_in_reader(id, cx);
                    }
                })),
            )
            .when(comics, |d| d.child(
                compact_button(
                    "nav-comics",
                    if short_nav { "" } else { "Comics" },
                    Some(Icon::Comics),
                    None,
                    self.route == Route::Comics,
                    false,
                    &th,
                )
                .tooltip(tip("Comics (Experimental) — read CBZ, CBR and folders of pictures with dictionary lookup (Ctrl+5)", th.dark))
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Comics, cx))),
            ))
            .child(divider_v(18.0, &th))
            .child(
                compact_button(
                    "menu-add-books",
                    if short_actions { "" } else { "Add books" },
                    Some(Icon::AddBooks),
                    Some(Icon::Expand),
                    self.open_menu == Some(OpenMenu::AddBooks),
                    false,
                    &th,
                )
                .tooltip(tip(
                    if self.store.settings.duchinese.enabled {
                        "Import local EPUB/TXT files, .hbook packages, or browse DuChinese, JJWXC, Slow Chinese & 두루책방 (Ctrl+O)"
                    } else {
                        "Import local EPUB/TXT files, .hbook packages, or browse JJWXC, Slow Chinese & 두루책방 (Ctrl+O)"
                    },
                    th.dark,
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_menu = if this.open_menu == Some(OpenMenu::AddBooks) {
                        None
                    } else {
                        Some(OpenMenu::AddBooks)
                    };
                    cx.notify();
                })),
            )
            .child(
                compact_button(
                    "menu-vocab",
                    if short_actions { "" } else { "Vocabulary" },
                    Some(Icon::Vocabulary),
                    None,
                    self.active_modal == Some(ActiveModal::Vocabulary),
                    false,
                    &th,
                )
                .tooltip(tip("Manage known words, curriculum levels, imported lists, lookups & names", th.dark))
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.active_modal == Some(ActiveModal::Vocabulary) {
                        this.modal_return = None;
                        this.close_active_modal(None, cx);
                    } else {
                        this.modal_return = None;
                        this.open_vocab(this.vocab_page, cx);
                    }
                })),
            )
            .child(
                compact_button(
                    "menu-help",
                    if short_actions { "" } else { "Help" },
                    Some(Icon::Help),
                    Some(Icon::Expand),
                    self.open_menu == Some(OpenMenu::Help),
                    false,
                    &th,
                )
                .tooltip(tip("Icons & buttons, shortcuts, analysis, news and updates", th.dark))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_menu = if this.open_menu == Some(OpenMenu::Help) {
                        None
                    } else {
                        Some(OpenMenu::Help)
                    };
                    cx.notify();
                })),
            );

        // Draggable spacer in the middle of the custom titlebar.
        // On Windows, GPUI's `WindowControlArea::Drag` returns `HTCAPTION` so dragging,
        // Aero Snap, dragging down from maximized to restore, and double-click maximize/restore
        // all work natively (and leaving a 5px top margin when windowed preserves `HTTOP` resize).
        let is_max = window.is_maximized();
        let drag_spacer = if cfg!(windows) {
            div()
                .flex_1()
                .h_full()
                .pt(if is_max { px(0.0) } else { px(5.0) })
                .child(
                    div()
                        .id("titlebar-drag")
                        .size_full()
                        .window_control_area(WindowControlArea::Drag),
                )
        } else {
            div().flex_1().h_full().child(
                div()
                    .id("titlebar-drag")
                    .size_full()
                    .on_mouse_down(MouseButton::Left, |ev, window, _| {
                        if ev.click_count == 2 {
                            window.zoom_window();
                        } else {
                            window.start_window_move();
                        }
                    })
                    .on_mouse_down(MouseButton::Right, |ev, window, _| {
                        window.show_window_menu(ev.position);
                    }),
            )
        };

        // Right utility buttons and Windows caption controls
        let mut right = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                icon_button(
                    "btn-sync-devices",
                    Icon::Sync,
                    self.active_modal == Some(ActiveModal::Sync),
                    self.sync_needs_attention().then_some(th.yellow),
                    &th,
                )
                .tooltip(tip("Sync with a phone or Dropbox", th.dark))
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.active_modal == Some(ActiveModal::Sync) {
                        this.modal_return = None;
                        this.close_active_modal(None, cx);
                    } else {
                        this.modal_return = None;
                        this.open_sync_modal(SyncTab::AndroidLan, cx);
                    }
                })),
            )
            .child(
                icon_button(
                    "btn-theme-menu",
                    Icon::Theme,
                    self.open_menu == Some(OpenMenu::Theme),
                    None,
                    &th,
                )
                .tooltip(tip(
                    format!("Choose app theme · {}", self.store.settings.theme.title()),
                    th.dark,
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_menu =
                        (this.open_menu != Some(OpenMenu::Theme)).then_some(OpenMenu::Theme);
                    cx.notify();
                })),
            )
            .child(
                icon_button(
                    "btn-settings",
                    Icon::Settings,
                    self.active_modal == Some(ActiveModal::Settings),
                    if self.installed_update.is_some() {
                        Some(th.green)
                    } else if self.pending_update.is_some() {
                        Some(th.blue)
                    } else {
                        None
                    },
                    &th,
                )
                .tooltip(tip(
                    if let Some((_, tag)) = &self.installed_update {
                        format!(
                            "Settings — Update {} ready to restart (Ctrl+,)",
                            format_update_tag(tag)
                        )
                    } else if let Some(rel) = &self.pending_update {
                        format!(
                            "Settings — Update available ({}) (Ctrl+,)",
                            format_update_tag(&rel.tag)
                        )
                    } else {
                        "Settings — Appearance, Reader, Dictionary, Anki & Read aloud (Ctrl+,)"
                            .to_owned()
                    },
                    th.dark,
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.active_modal == Some(ActiveModal::Settings) {
                        this.modal_return = None;
                        this.close_active_modal(None, cx);
                    } else {
                        this.modal_return = None;
                        let target =
                            if this.installed_update.is_some() || this.pending_update.is_some() {
                                this.settings_about_tab = AboutTab::Updates;
                                SettingsPage::About
                            } else {
                                this.settings_page
                            };
                        this.open_settings(target, cx);
                    }
                })),
            );

        if cfg!(windows) {
            // Use GPUI's native `WindowControlArea` without `.on_click` interception so
            // `HTMINBUTTON` / `HTMAXBUTTON` / `HTCLOSE` handle minimize, maximize/restore
            // toggle (plus Windows 11 Snap Layouts), and `WM_CLOSE` (`on_window_should_close`).
            right = right
                .child(divider_v(18.0, &th))
                .child(
                    div()
                        .id("win-min")
                        .w(th.sz(44.0))
                        .h(th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(th.hover_fill))
                        .window_control_area(WindowControlArea::Min)
                        .child(icon(Icon::Minimise, 14.0, false, th.subtext1)),
                )
                .child(
                    div()
                        .id("win-max")
                        .w(th.sz(44.0))
                        .h(th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(th.hover_fill))
                        .window_control_area(WindowControlArea::Max)
                        .child(icon(
                            if is_max {
                                Icon::Restore
                            } else {
                                Icon::Maximise
                            },
                            13.0,
                            false,
                            th.subtext1,
                        )),
                )
                .child(
                    div()
                        .id("win-close")
                        .w(th.sz(46.0))
                        .h(th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(|s| s.bg(hex(0xc42b1c)))
                        .window_control_area(WindowControlArea::Close)
                        .child(icon(Icon::Close, 14.0, false, th.subtext1)),
                );
        } else if linux_csd {
            let controls = window.window_controls();
            right = right.child(divider_v(18.0, &th));
            if controls.minimize {
                right = right.child(
                    div()
                        .id("win-min")
                        .w(th.sz(40.0))
                        .h(th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(th.hover_fill))
                        .tooltip(tip("Minimize", th.dark))
                        .on_click(|_, window, _| window.minimize_window())
                        .child(icon(Icon::Minimise, 14.0, false, th.subtext1)),
                );
            }
            if controls.maximize {
                right = right.child(
                    div()
                        .id("win-max")
                        .w(th.sz(40.0))
                        .h(th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(th.hover_fill))
                        .tooltip(tip(if is_max { "Restore" } else { "Maximize" }, th.dark))
                        .on_click(|_, window, _| window.zoom_window())
                        .child(icon(
                            if is_max {
                                Icon::Restore
                            } else {
                                Icon::Maximise
                            },
                            13.0,
                            false,
                            th.subtext1,
                        )),
                );
            }
            right = right.child(
                div()
                    .id("win-close")
                    .w(th.sz(44.0))
                    .h(th.sz(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(hex(0xc42b1c)))
                    .tooltip(tip("Close", th.dark))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_window(window, cx);
                    }))
                    .child(icon(Icon::Close, 14.0, false, th.subtext1)),
            );
        }

        bar = bar.child(left).child(drag_spacer).child(right);
        bar
    }

    pub(super) fn render_open_dropdown(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let menu = self.open_menu?;
        let th = self.theme();
        let reduce = self.reduce_motion;

        if menu == OpenMenu::Update {
            return Some(self.render_update_popover(&th, reduce, cx));
        }

        let left_inset = if cfg!(target_os = "macos") && !window.is_fullscreen() {
            76.0
        } else {
            12.0
        };
        let vp_w: f32 = window.viewport_size().width.into();
        let (mut more, mut more_short) = if self.store.settings.comics {
            (94.0, 38.0)
        } else {
            (0.0, 0.0)
        };
        if self.store.settings.review {
            let badge = match self.review_waiting() {
                0 => 0.0,
                n => 22.0 + 7.0 * n.min(1000).ilog10() as f32,
            };
            more += 84.0 + badge;
            more_short += 38.0 + badge;
        }
        let nav_width = if vp_w < (970.0 + more) * th.ui_scale {
            230.0 + more_short
        } else {
            456.0 + more
        };
        let actions_width = if vp_w < (1120.0 + more) * th.ui_scale {
            114.0
        } else {
            230.0
        };
        let (left_px, pop) = match menu {
            OpenMenu::Update => unreachable!(),
            OpenMenu::Theme => {
                let width = 266.0 * th.ui_scale;
                let right = if cfg!(windows) { 147.0 } else { 12.0 };
                let max_h = f32::from(window.viewport_size().height) - 44.0 * th.ui_scale - 28.0;
                (
                    (vp_w - width - right * th.ui_scale).max(12.0),
                    popover_surface(&th).w(px(width)).child(
                        div()
                            .id("theme-menu-scroll")
                            .max_h(px(max_h.max(80.0)))
                            .overflow_y_scroll()
                            .child(modals::appearance_picker(self, &th, true, cx)),
                    ),
                )
            }
            OpenMenu::AddBooks => (
                left_inset + nav_width * th.ui_scale,
                popover_surface(&th)
                    .min_w(th.sz(246.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        menu_row(
                            "m-add-files",
                            "From files…",
                            Some(Icon::Import),
                            Some("Ctrl+O"),
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.pick_and_open_book(cx))),
                    )
                    .child(divider_h(&th))
                    .when(self.store.settings.duchinese.enabled, |d| {
                        d.child(
                            menu_row("m-add-du", "DuChinese…", Some(Icon::Browse), None, &th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_catalogue_modal(CatalogueTab::DuChinese, cx);
                                })),
                        )
                    })
                    .child(
                        menu_row(
                            "m-add-jj",
                            "JJWXC (晋江文学城)…",
                            Some(Icon::Browse),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_catalogue_modal(CatalogueTab::Jjwxc, cx);
                        })),
                    )
                    .child(
                        menu_row(
                            "m-add-cp",
                            "Gongzicp (长佩文学)…",
                            Some(Icon::Browse),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_catalogue_modal(CatalogueTab::Gongzicp, cx);
                        })),
                    )
                    .child(
                        menu_row(
                            "m-add-my",
                            "Myrics (米國度)…",
                            Some(Icon::Browse),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_catalogue_modal(CatalogueTab::Myrics, cx);
                        })),
                    )
                    .child(
                        menu_row("m-add-sc", "Slow Chinese…", Some(Icon::Browse), None, &th)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_catalogue_modal(CatalogueTab::SlowChinese, cx);
                            })),
                    )
                    .child(
                        menu_row(
                            "m-add-kr",
                            "두루책방 (Korean)…",
                            Some(Icon::Browse),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_catalogue_modal(CatalogueTab::Duru, cx);
                        })),
                    )
                    .child(divider_h(&th))
                    .child(
                        menu_row(
                            "m-add-hbook",
                            "Import audio package (.hbook)…",
                            Some(Icon::Audiobook),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_menu = None;
                            this.import_hbook_dialog(cx);
                        })),
                    ),
            ),
            OpenMenu::Help => (
                left_inset + (nav_width + actions_width) * th.ui_scale,
                popover_surface(&th)
                    .min_w(th.sz(230.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        menu_row(
                            "m-help-whatsnew",
                            "What’s new",
                            Some(Icon::WhatsNew),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_whats_new(cx);
                        })),
                    )
                    .child(divider_h(&th))
                    .child(
                        menu_row(
                            "m-help-method",
                            "How analysis works",
                            Some(Icon::Info),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings_about_tab = AboutTab::HowItWorks;
                            this.open_settings(SettingsPage::About, cx);
                        })),
                    )
                    .child(
                        menu_row(
                            "m-help-controls",
                            "Icons & buttons",
                            Some(Icon::Help),
                            self.guide_f1_available().then_some("F1"),
                            &th,
                        )
                        .on_click(cx.listener(|this, _, win, cx| this.open_guide(win, cx))),
                    )
                    .child(
                        menu_row(
                            "m-help-keys",
                            "Keyboard shortcuts",
                            Some(Icon::Shortcuts),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_settings(SettingsPage::Shortcuts, cx);
                        })),
                    )
                    .child(
                        menu_row(
                            "m-help-about",
                            "About & updates…",
                            Some(Icon::Info),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings_about_tab = AboutTab::Updates;
                            this.open_settings(SettingsPage::About, cx);
                        })),
                    ),
            ),
        };

        let clamped_left = left_px.min((vp_w - 260.0 * th.ui_scale).max(12.0));

        Some(
            div()
                .id("dropdown-backdrop")
                .occlude()
                .absolute()
                .top(th.sz(44.0))
                .left_0()
                .right_0()
                .bottom_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(6.0))
                        .left(px(clamped_left))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            pop.with_animation("drop-anim", motion::snappy(reduce), |el, t| {
                                el.opacity(t)
                            }),
                        ),
                ),
        )
    }

    /// What installing `pending_update` still has to download.
    fn update_size_label(&self, rel: &hanstat::update::Release) -> String {
        if self.update_ready {
            "downloaded".to_owned()
        } else {
            format!("{:.1} MB", rel.size as f64 / (1024.0 * 1024.0))
        }
    }

    pub(super) fn render_update_popover(
        &self,
        th: &YeduTheme,
        reduce: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ver = hanstat::update::version_string();
        let disabled_reason = hanstat::update::disabled_reason();
        let can_install = disabled_reason.is_none();

        let (title, title_color, subtitle) = if let Some((_, tag)) = &self.installed_update {
            (
                "Update ready".to_owned(),
                th.green_ink,
                format!("v{ver} → {} installed", format_update_tag(tag)),
            )
        } else if self.update_installing {
            let sub = if let Some(rel) = &self.pending_update {
                format!("v{ver} → {}", format_update_tag(&rel.tag))
            } else {
                format!("v{ver}")
            };
            ("Installing update…".to_owned(), th.blue_ink, sub)
        } else if let Some(rel) = &self.pending_update {
            (
                "Update available".to_owned(),
                th.blue_ink,
                format!(
                    "v{ver} → {} · {}",
                    format_update_tag(&rel.tag),
                    self.update_size_label(rel)
                ),
            )
        } else {
            (
                format!("夜读 v{ver}"),
                th.text,
                if self.update_checking {
                    "Checking GitHub Releases…".to_owned()
                } else {
                    "Current desktop version".to_owned()
                },
            )
        };

        let mut pop = popover_surface(th)
            .w(th.sz(316.0))
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(th.sz(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(title_color)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(th.sz(11.5))
                            .text_color(th.muted)
                            .child(subtitle),
                    ),
            );

        // Release notes preview when a pending update has notes.
        if self.installed_update.is_none()
            && let Some(rel) = &self.pending_update
        {
            let notes = update_notes_preview(&rel.notes);
            if !notes.is_empty() {
                pop = pop.child(
                    div()
                        .id("update-pop-notes")
                        .w_full()
                        .max_h(th.sz(132.0))
                        .overflow_y_scroll()
                        .p(px(9.0))
                        .rounded(px(8.0))
                        .bg(th.mantle)
                        .border_1()
                        .border_color(th.hairline)
                        .text_size(th.sz(11.5))
                        .line_height(th.sz(16.5))
                        .text_color(th.subtext1)
                        .child(notes),
                );
            }
        }

        // Live progress bar while downloading / installing.
        if self.update_installing {
            let frac = match self.update_install_stage {
                Some(UpdateInstallStage::Downloading { done, total }) if total > 0 => {
                    (done as f32 / total as f32).clamp(0.0, 1.0)
                }
                Some(UpdateInstallStage::Installing) => 1.0,
                _ => 0.0,
            };
            let status_line = self
                .update_status
                .clone()
                .unwrap_or_else(|| "Downloading update…".to_owned());
            pop = pop.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w_full()
                            .h(px(5.0))
                            .rounded_full()
                            .bg(th.surface0)
                            .overflow_hidden()
                            .child(div().h_full().w(gpui::relative(frac)).bg(th.blue)),
                    )
                    .child(
                        div()
                            .text_size(th.sz(11.5))
                            .text_color(th.subtext1)
                            .child(status_line),
                    )
                    .when(self.update_restart_after, |d| {
                        d.child(
                            div()
                                .text_size(th.sz(11.0))
                                .text_color(th.muted)
                                .child("夜读 will restart automatically when ready."),
                        )
                    }),
            );
        } else if let Some(st) = &self.update_status {
            let redundant = (self.pending_update.is_some() && st.starts_with("Update available:"))
                || (self.installed_update.is_some() && st.starts_with("Installed "))
                || (self.update_checking && st.starts_with("Checking "));
            if !redundant {
                let is_err = st.contains("failed:") || st.contains("Cannot ");
                pop = pop.child(
                    div()
                        .w_full()
                        .p(px(9.0))
                        .rounded(px(8.0))
                        .bg(if is_err {
                            with_alpha(th.red, 0.12)
                        } else {
                            th.mantle
                        })
                        .border_1()
                        .border_color(if is_err {
                            with_alpha(th.red, 0.35)
                        } else {
                            th.hairline
                        })
                        .text_size(th.sz(11.5))
                        .line_height(th.sz(16.0))
                        .text_color(if is_err { th.red_ink } else { th.subtext1 })
                        .child(st.clone()),
                );
            }
        }

        // Primary action(s).
        if self.installed_update.is_some() {
            pop = pop.child(
                button(
                    "upd-pop-restart",
                    "Restart 夜读",
                    Some(Icon::Refresh),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .w_full()
                .h(th.sz(32.0))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.restart_app(window, cx);
                })),
            );
        } else if self.pending_update.is_some() {
            if can_install {
                let primary_label = if self.update_installing {
                    if self.update_restart_after {
                        "Installing & restarting…"
                    } else {
                        "Restart when ready"
                    }
                } else if self.update_ready {
                    "Restart to update"
                } else {
                    "Install & restart"
                };
                let primary_disabled = self.update_installing && self.update_restart_after;
                pop = pop.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            button(
                                "upd-pop-install-restart",
                                primary_label,
                                Some(if self.update_installing {
                                    Icon::Refresh
                                } else {
                                    Icon::Download
                                }),
                                ButtonVariant::Primary,
                                primary_disabled,
                                th,
                            )
                            .w_full()
                            .h(th.sz(32.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.install_pending_update_bg(true, cx);
                            })),
                        )
                        .when(!self.update_installing, |col| {
                            col.child(
                                button(
                                    "upd-pop-install-only",
                                    "Install without restarting",
                                    Some(Icon::Download),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .w_full()
                                .h(th.sz(30.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.install_pending_update_bg(false, cx);
                                    },
                                )),
                            )
                        }),
                );
            } else {
                if let Some(reason) = disabled_reason {
                    pop = pop.child(
                        div()
                            .w_full()
                            .p(px(9.0))
                            .rounded(px(8.0))
                            .bg(th.mantle)
                            .text_size(th.sz(11.5))
                            .line_height(th.sz(16.0))
                            .text_color(th.subtext1)
                            .child(reason),
                    );
                }
                pop = pop.child(
                    button(
                        "upd-pop-releases",
                        "Open Releases page",
                        Some(Icon::GoToSource),
                        ButtonVariant::Primary,
                        false,
                        th,
                    )
                    .w_full()
                    .h(th.sz(32.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        cx.open_url(hanstat::update::RELEASES_PAGE);
                        cx.notify();
                    })),
                );
            }
        } else {
            pop = pop.child(
                button(
                    "upd-pop-check",
                    if self.update_checking {
                        "Checking…"
                    } else {
                        "Check for updates"
                    },
                    Some(Icon::Refresh),
                    ButtonVariant::Secondary,
                    self.update_checking,
                    th,
                )
                .w_full()
                .h(th.sz(30.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.check_for_updates_bg(cx);
                })),
            );
        }

        // Secondary links.
        pop = pop.child(divider_h(th)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    menu_row(
                        "upd-pop-whatsnew",
                        "What’s new",
                        Some(Icon::WhatsNew),
                        None,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_whats_new(cx);
                    })),
                )
                .child(
                    menu_row(
                        "upd-pop-about",
                        "About & updates…",
                        Some(Icon::Info),
                        None,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_settings(SettingsPage::About, cx);
                    })),
                ),
        );

        div()
            .id("dropdown-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom(th.sz(28.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_menu = None;
                cx.notify();
            }))
            .child(
                div()
                    .absolute()
                    .bottom(px(6.0))
                    .right(px(14.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        pop.with_animation("drop-anim", motion::snappy(reduce), |el, t| {
                            el.opacity(t)
                        }),
                    ),
            )
    }

    pub(super) fn render_status_version_pill(
        &self,
        th: &YeduTheme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ver = hanstat::update::version_string();
        let menu_open = self.open_menu == Some(OpenMenu::Update);

        let base = div()
            .id("status-version")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.0))
            .whitespace_nowrap()
            .cursor(CursorStyle::PointingHand)
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_menu = if this.open_menu == Some(OpenMenu::Update) {
                    None
                } else {
                    Some(OpenMenu::Update)
                };
                cx.notify();
            }));

        if self.update_installing {
            let label = match self.update_install_stage {
                Some(UpdateInstallStage::Downloading { done, total }) if total > 0 => {
                    let pct = ((done as f64 / total as f64) * 100.0).round() as u32;
                    format!("v{ver} · Updating {pct}%")
                }
                Some(UpdateInstallStage::Installing) => format!("v{ver} · Installing…"),
                _ => format!("v{ver} · Updating…"),
            };
            let tip_text = self
                .update_status
                .clone()
                .unwrap_or_else(|| "Installing update… Click for details".to_owned());
            let bg_hover = with_alpha(th.blue, 0.24);
            base.px(px(8.0))
                .py(px(1.5))
                .rounded_full()
                .bg(with_alpha(th.blue, if menu_open { 0.24 } else { 0.16 }))
                .border_1()
                .border_color(with_alpha(th.blue, 0.42))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.blue_ink)
                .hover(move |s| s.bg(bg_hover))
                .tooltip(tip(tip_text, th.dark))
                .child(icon(Icon::Download, 11.5, false, th.blue_ink))
                .child(label)
        } else if let Some((_, tag)) = &self.installed_update {
            let vtag = format_update_tag(tag);
            let bg_hover = with_alpha(th.green, 0.28);
            base.px(px(8.0))
                .py(px(1.5))
                .rounded_full()
                .bg(with_alpha(th.green, if menu_open { 0.28 } else { 0.18 }))
                .border_1()
                .border_color(with_alpha(th.green, 0.46))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.green_ink)
                .hover(move |s| s.bg(bg_hover))
                .tooltip(tip(
                    format!("{vtag} installed — Click to restart 夜读"),
                    th.dark,
                ))
                .child(icon(Icon::Refresh, 11.5, false, th.green_ink))
                .child(format!("v{ver} · Restart to {vtag}"))
        } else if let Some(rel) = &self.pending_update {
            let vtag = format_update_tag(&rel.tag);
            let bg_hover = with_alpha(th.blue, 0.26);
            base.px(px(8.0))
                .py(px(1.5))
                .rounded_full()
                .bg(with_alpha(th.blue, if menu_open { 0.26 } else { 0.16 }))
                .border_1()
                .border_color(with_alpha(th.blue, 0.42))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.blue_ink)
                .hover(move |s| s.bg(bg_hover))
                .tooltip(tip(
                    format!(
                        "Update available: {vtag} ({}) — Click to install & restart",
                        self.update_size_label(rel)
                    ),
                    th.dark,
                ))
                .child(
                    div()
                        .w(px(6.0))
                        .h(px(6.0))
                        .rounded_full()
                        .bg(th.blue)
                        .flex_none(),
                )
                .child(format!("v{ver} → {vtag}"))
        } else {
            let hover_fill = th.hover_fill;
            let text_col = th.text;
            base.px(px(6.0))
                .py(px(1.5))
                .rounded(px(6.0))
                .text_color(if menu_open { th.text } else { th.muted })
                .when(menu_open, |d| d.bg(hover_fill))
                .hover(move |s| s.bg(hover_fill).text_color(text_col))
                .tooltip(tip(
                    format!("夜读 v{ver} — Click to check for updates"),
                    th.dark,
                ))
                .child(format!("v{ver}"))
        }
    }

    pub(super) fn render_home_cover_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let menu = self.home_cover_menu.clone()?;
        let book = self.store.books.iter().find(|b| b.id == menu.book_id)?;
        let th = self.theme();
        let reduce = self.reduce_motion;
        let book_id = book.id.clone();
        let marked_read = book.marked_read;
        let has_place = rs::left_at(&book_id).is_some();
        let has_stats = rs::with(|st| {
            st.books.get(&book_id).is_some_and(|b| {
                let t = b.totals();
                t.read_secs >= 1.0
                    || t.read_chars > 0
                    || t.listen_secs >= 1.0
                    || b.finished.is_some()
            })
        });
        let show_recent_opt = has_place || book.last_read.is_some();
        let show_reset_opt = has_place || has_stats;

        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();
        let menu_w = 228.0_f32 * th.ui_scale;
        let row_count = 5
            + usize::from(cfg!(feature = "lastingtales"))
            + usize::from(show_recent_opt)
            + usize::from(show_reset_opt);
        let menu_h = (row_count as f32 * 34.0 + 30.0) * th.ui_scale;
        let min_top = 52.0_f32 * th.ui_scale;
        let left_px = f32::from(menu.position.x)
            .min((vp_w - menu_w - 14.0).max(14.0))
            .max(14.0);
        let top_px = (f32::from(menu.position.y) + 6.0)
            .min((vp_h - menu_h - 14.0).max(min_top))
            .max(min_top);

        let id_ov = book_id.clone();
        #[cfg(feature = "lastingtales")]
        let id_lt = book_id.clone();
        let id_mark = book_id.clone();
        let id_hide = book_id.clone();
        let id_reset = book_id.clone();
        let id_del = book_id.clone();

        let mut pop = popover_surface(&th).w(px(menu_w)).child(
            menu_row(
                "hc-overview",
                "Overview",
                Some(Icon::BookAnalysis),
                None,
                &th,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.home_cover_menu = None;
                this.open_book_in_analysis(&id_ov, cx);
            })),
        );
        let id_edit = book_id.clone();
        pop = pop.child(
            menu_row("hc-edit", "Edit book…", Some(Icon::Edit), None, &th)
                .on_click(cx.listener(move |this, _, _, cx| this.edit_book(&id_edit, None, cx))),
        );
        let id_file = book_id.clone();
        pop = pop.child(
            menu_row(
                "hc-replace",
                "Replace file…",
                Some(Icon::Refresh),
                None,
                &th,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.pick_replacement(&id_file, cx))),
        );
        #[cfg(feature = "lastingtales")]
        {
            let lt_sum = self.lt_book_summary(&id_lt);
            let lt_label = match lt_sum {
                Some(s) => format!("LastingTales · {s}"),
                None => "LastingTales…".to_owned(),
            };
            let lt_active = self.lt_book_has_active_journey(&id_lt);
            let lt_fg = if lt_active { th.mauve_ink } else { th.text };
            let lt_hover = th.hover_fill;
            pop = pop.child(
                div()
                    .id("hc-lastingtales")
                    .flex()
                    .items_center()
                    .gap(th.sz(9.0))
                    .h(th.sz(30.0))
                    .px(th.sz(10.0))
                    .rounded(px(7.0))
                    .cursor(CursorStyle::PointingHand)
                    .text_size(gpui::rems(12.5 / 16.0))
                    .text_color(lt_fg)
                    .hover(move |s| s.bg(lt_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.home_cover_menu = None;
                        if let Some(entry) = this.store.history.find(&id_lt).cloned() {
                            this.lt_open_book(&entry.id, &entry.path, None, cx);
                        }
                    }))
                    .child(crate::lastingtales::lt_icon(14.0, lt_fg))
                    .child(lt_label),
            );
        }
        pop = pop.child(
            menu_row(
                "hc-mark",
                if marked_read {
                    "Edit reading dates…"
                } else {
                    "Mark as read or started…"
                },
                Some(if marked_read {
                    Icon::Complete
                } else {
                    Icon::Confirm
                }),
                None,
                &th,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.home_cover_menu = None;
                this.edit_reading_dates(&id_mark, cx);
            })),
        );

        if show_recent_opt || show_reset_opt {
            pop = pop.child(divider_h(&th));
        }
        if show_recent_opt {
            pop = pop.child(
                menu_row(
                    "hc-hide",
                    "Remove from recently read",
                    Some(Icon::Hidden),
                    None,
                    &th,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.home_cover_menu = None;
                    this.hide_book_from_recent(&id_hide, cx);
                })),
            );
        }
        if show_reset_opt {
            pop = pop.child(
                menu_row(
                    "hc-reset",
                    "Reset reading data…",
                    Some(Icon::Undo),
                    None,
                    &th,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_reset_book_modal(&id_reset, cx);
                })),
            );
        }

        pop = pop.child(divider_h(&th)).child(
            div()
                .id("hc-delete")
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(7.0))
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(with_alpha(th.red, 0.14)))
                .flex()
                .items_center()
                .gap(px(9.0))
                .text_size(th.sz(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.red_ink)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request_remove_book_from_library(&id_del, cx);
                }))
                .child(icon(Icon::Delete, 14.5, false, th.red_ink))
                .child("Delete from Library"),
        );

        Some(
            div()
                .id("home-cover-menu-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.home_cover_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(left_px))
                        .top(px(top_px))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(pop.with_animation(
                            "hc-menu-anim",
                            motion::snappy(reduce),
                            |el, t| el.opacity(t),
                        )),
                ),
        )
    }

    pub(super) fn render_stats_book_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let menu = self.stats_book_menu.clone()?;
        let th = self.theme();
        let reduce = self.reduce_motion;
        let book_id = menu.book_id.clone();

        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();
        let menu_w = 228.0_f32 * th.ui_scale;
        let marked = self.store.known.read_book(&book_id).is_some();
        let has_sessions = rs::with(|st| {
            st.books
                .get(&book_id)
                .is_some_and(|b| !b.days.is_empty() || b.finished.is_some())
        });
        let menu_h = (if menu.in_library { 162.0 } else { 52.0 }
            + if marked && !menu.in_library {
                36.0
            } else {
                0.0
            })
            * th.ui_scale;
        let min_top = 52.0_f32 * th.ui_scale;
        let left_px = f32::from(menu.position.x)
            .min((vp_w - menu_w - 14.0).max(14.0))
            .max(14.0);
        let top_px = (f32::from(menu.position.y) + 6.0)
            .min((vp_h - menu_h - 14.0).max(min_top))
            .max(min_top);

        let mut pop = popover_surface(&th).w(px(menu_w));
        if menu.in_library {
            let id_read = book_id.clone();
            let id_ov = book_id.clone();
            pop = pop
                .child(
                    menu_row("sb-open", "Open in Reader", Some(Icon::Reader), None, &th).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.stats_book_menu = None;
                            this.open_book_in_reader(&id_read, cx);
                        }),
                    ),
                )
                .child(
                    menu_row(
                        "sb-overview",
                        "Overview",
                        Some(Icon::BookAnalysis),
                        None,
                        &th,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.stats_book_menu = None;
                        this.open_book_in_analysis(&id_ov, cx);
                    })),
                )
                .child(divider_h(&th));
        }
        if marked || menu.in_library {
            let edit_id = book_id.clone();
            pop = pop.child(
                menu_row(
                    "sb-edit-dates",
                    if marked {
                        "Edit reading dates…"
                    } else {
                        "Mark as read or started…"
                    },
                    Some(Icon::Complete),
                    None,
                    &th,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.stats_book_menu = None;
                    this.edit_reading_dates(&edit_id, cx);
                })),
            );
        }
        let id_del = book_id;
        if !marked || has_sessions {
            pop = pop.child(
                div()
                    .id("sb-delete-stats")
                    .w_full()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(7.0))
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(with_alpha(th.red, 0.14)))
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .text_size(th.sz(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.red_ink)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_delete_book_stats_modal(&id_del, cx);
                    }))
                    .child(icon(Icon::Delete, 14.5, false, th.red_ink))
                    .child("Delete reading stats…"),
            );
        }

        Some(
            div()
                .id("stats-book-menu-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.stats_book_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        this.stats_book_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(left_px))
                        .top(px(top_px))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(pop.with_animation(
                            "sb-menu-anim",
                            motion::snappy(reduce),
                            |el, t| el.opacity(t),
                        )),
                ),
        )
    }

    pub fn render_delete_books_confirm_dialog(&self, cx: &mut Context<Self>) -> Div {
        let th = self.theme();
        let Some(targets) = self.pending_delete_books.as_ref() else {
            return div();
        };
        let n = targets.len();
        let sync_active = self.is_sync_active();
        let delete_all = sync_active && self.pending_delete_all_devices;
        let heading = if n == 1 {
            "Delete book?".to_owned()
        } else {
            format!("Delete {n} books?")
        };
        let body = if n == 1 {
            format!(
                "Choose how to remove “{}” from your library. Reading stats stay intact.",
                targets[0].1
            )
        } else {
            let preview: Vec<&str> = targets.iter().take(3).map(|(_, t)| t.as_str()).collect();
            let extra = n.saturating_sub(3);
            let list = if extra > 0 {
                format!("{} and {extra} more", preview.join(", "))
            } else {
                preview.join(", ")
            };
            format!(
                "Choose how to remove {n} books ({list}) from your library. Reading stats stay intact."
            )
        };
        let simple_body = if n == 1 {
            format!(
                "Are you sure you want to delete “{}” from your library? Reading stats stay intact.",
                targets[0].1
            )
        } else {
            let preview: Vec<&str> = targets.iter().take(3).map(|(_, t)| t.as_str()).collect();
            let extra = n.saturating_sub(3);
            let list = if extra > 0 {
                format!("{} and {extra} more", preview.join(", "))
            } else {
                preview.join(", ")
            };
            format!(
                "Are you sure you want to delete {n} books ({list}) from your library? Reading stats stay intact."
            )
        };
        let confirm_label = if sync_active {
            if delete_all {
                "Delete on all devices"
            } else {
                "Remove from this device"
            }
        } else if n == 1 {
            "Delete book"
        } else {
            "Delete books"
        };

        let content = div()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .when_some(self.chinese_ui_font_family(), |d, f| d.font_family(f))
                    .text_size(th.sz(13.0))
                    .line_height(th.sz(19.0))
                    .text_color(th.subtext1)
                    .child(if sync_active { body } else { simple_body }),
            )
            .when(sync_active, |d| {
                d.child(delete_scope(
                    delete_all,
                    "Keeps copies on other devices and Dropbox; won’t auto-download here again.",
                    |this, all| this.pending_delete_all_devices = all,
                    &th,
                    cx,
                ))
            });

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                button(
                    "del-confirm-cancel",
                    "Cancel",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    &th,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_active_modal(Some(window), cx);
                })),
            )
            .child(
                button(
                    "del-confirm-ok",
                    confirm_label,
                    Some(Icon::Delete),
                    ButtonVariant::Danger,
                    false,
                    &th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_pending_delete_books(cx);
                })),
            );

        let close_btn = icon_button("del-confirm-x", Icon::Close, false, None, &th)
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            }))
            .into_any_element();

        crate::components::modal_frame(
            450.0,
            None,
            heading,
            None,
            close_btn,
            content.into_any_element(),
            Some(footer.into_any_element()),
            &th,
        )
    }

    pub fn render_delete_file_dialog(&self, cx: &mut Context<Self>) -> Div {
        let th = self.theme();
        let Some(f) = self.pending_file_delete.as_ref() else {
            return div();
        };
        let (heading, what) = match f.kind {
            "dict" => (
                "Delete dictionary?",
                format!("the dictionary “{}”", f.title),
            ),
            "font" => ("Delete font?", format!("the font “{}”", f.title)),
            "vn_bg" => ("Delete background?", "this background".to_owned()),
            _ => ("Reset goal sound?", "your goal sound".to_owned()),
        };
        let synced = crate::sync_files::is_synced(f.kind);
        let body = if synced {
            format!("Where should {what} be deleted?")
        } else {
            format!("Delete {what}? This cannot be undone.")
        };
        let content = div()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .when_some(self.chinese_ui_font_family(), |d, f| d.font_family(f))
                    .text_size(th.sz(13.0))
                    .line_height(th.sz(19.0))
                    .text_color(th.subtext1)
                    .child(body),
            )
            .when(synced, |d| {
                d.child(delete_scope(
                    f.everywhere,
                    "Stays on your other devices and in Dropbox. Sync won’t bring it back here until you add it again.",
                    |this, all| {
                        if let Some(f) = this.pending_file_delete.as_mut() {
                            f.everywhere = all;
                        }
                    },
                    &th,
                    cx,
                ))
            });
        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                button(
                    "fdel-cancel",
                    "Cancel",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    &th,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_active_modal(Some(window), cx);
                })),
            )
            .child(
                button(
                    "fdel-ok",
                    match (synced, f.everywhere) {
                        (true, true) => "Delete on all devices",
                        (true, false) => "Delete from this device",
                        _ => "Delete",
                    },
                    Some(Icon::Delete),
                    ButtonVariant::Danger,
                    false,
                    &th,
                )
                .on_click(cx.listener(|this, _, _, cx| this.confirm_delete_file(cx))),
            );
        let close = icon_button("fdel-x", Icon::Close, false, None, &th)
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            }))
            .into_any_element();
        crate::components::modal_frame(
            450.0,
            None,
            heading.to_owned(),
            None,
            close,
            content.into_any_element(),
            Some(footer.into_any_element()),
            &th,
        )
    }

    pub(super) fn render_status_bar(&mut self, cx: &mut Context<Self>) -> Div {
        let th = self.theme();
        let left_text = if let Some(warn) = &self.store.load_warning {
            warn.clone()
        } else if self.route == Route::Book
            && let Some(b) = &self.store.open_book
        {
            b.path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&b.title)
                .to_owned()
        } else if self.store.books.is_empty() {
            "Add books to start reading.".to_owned()
        } else {
            let n = self.store.books.len();
            format!("{n} {}", if n == 1 { "book" } else { "books" })
        };

        // Collapse simultaneous background jobs into a single status pill so the right edge never overflows.
        let mut job_parts: Vec<String> = Vec::new();
        let can_stop_batch = self.batch_status.is_some();
        if let Some(st) = &self.batch_status {
            job_parts.push(st.clone());
        } else if self.book_analyzing {
            job_parts.push("Analysing book…".to_owned());
        }
        if let Some(st) = self
            .style_rater
            .as_ref()
            .and(self.style_rater_status.as_ref())
        {
            job_parts.push(st.clone());
        }
        let unified_job = (!job_parts.is_empty()).then(|| job_parts.join(" · "));

        div()
            .w_full()
            .h(th.sz(28.0))
            .px(px(14.0))
            .bg(th.crust)
            .border_t_1()
            .border_color(th.hairline)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .text_size(gpui::rems(11.5 / 16.0))
            .text_color(th.muted)
            .child(div().min_w_0().truncate().child(left_text))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .when_some(unified_job, |d, st| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(9.0))
                                .py(px(1.5))
                                .rounded_full()
                                .bg(with_alpha(th.blue, 0.16))
                                .border_1()
                                .border_color(with_alpha(th.blue, 0.36))
                                .text_color(th.blue_ink)
                                .font_weight(FontWeight::MEDIUM)
                                .child(div().max_w(px(360.0)).truncate().child(st))
                                .when(can_stop_batch, |p| {
                                    p.child(
                                        div()
                                            .id("status-batch-stop")
                                            .flex()
                                            .items_center()
                                            .gap(px(3.0))
                                            .px(px(6.0))
                                            .py(px(0.5))
                                            .rounded(px(4.0))
                                            .bg(with_alpha(th.red, 0.20))
                                            .text_color(th.red_ink)
                                            .cursor(CursorStyle::PointingHand)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.stop_batch_analysis(cx);
                                            }))
                                            .child(icon(Icon::Stop, 11.0, false, th.red_ink))
                                            .child("Stop"),
                                    )
                                }),
                        )
                    })
                    .child(self.render_status_version_pill(&th, cx)),
            )
    }

    /// Top-level passive notification & undo stack floating above both the Reader and modals.
    pub(super) fn render_floating_notifications(
        &self,
        in_reader: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let th = self.theme();
        let now = Instant::now();
        let active_toast = self.toast.as_ref().filter(|t| now < t.until).map(|t| {
            let undo = match (&t.card, &t.edit) {
                (Some(card), _) => Some(ToastUndo::Card(card.clone())),
                (_, Some(edit)) => Some(ToastUndo::Edit(edit.clone())),
                _ => None,
            };
            (t.msg.clone(), t.reminder_kind, undo)
        });
        let active_undo = self
            .pending_book_undo
            .as_ref()
            .filter(|u| now < u.until)
            .and_then(|u| {
                let taken = &u.taken;
                if taken.len() == 1 {
                    Some(format!("Removed “{}”", taken[0].1.title))
                } else if !taken.is_empty() {
                    Some(format!("Removed {} books", taken.len()))
                } else {
                    None
                }
            });

        if active_toast.is_none() && active_undo.is_none() {
            return None;
        }

        let bottom_offset = if self.studying() {
            96.0
        } else if self.comic_shown().is_some() {
            56.0
        } else if in_reader {
            if self.bottom_bar.has_any_text() {
                44.0
            } else {
                16.0
            }
        } else {
            40.0
        };

        let mut stack = div()
            .absolute()
            .right(px(16.0))
            .bottom(th.sz(bottom_offset))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.0));

        if let Some(undo_msg) = active_undo {
            stack = stack.child(
                div()
                    .id("floating-undo-book")
                    .max_w(th.sz(420.0))
                    .px(th.sz(12.0))
                    .py(th.sz(8.0))
                    .rounded(px(10.0))
                    .bg(th.popover_bg)
                    .border_1()
                    .border_color(with_alpha(th.peach, 0.45))
                    .shadow(th.popover_shadow())
                    .flex()
                    .items_center()
                    .gap(th.sz(10.0))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(th.sz(12.5))
                            .text_color(th.text)
                            .child(undo_msg),
                    )
                    .child(
                        div()
                            .id("floating-undo-btn")
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(th.sz(9.0))
                            .py(th.sz(3.0))
                            .rounded(px(6.0))
                            .bg(with_alpha(th.peach, 0.18))
                            .border_1()
                            .border_color(with_alpha(th.peach, 0.42))
                            .cursor(CursorStyle::PointingHand)
                            .text_size(th.sz(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.peach_ink)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.undo_remove_book(cx);
                            }))
                            .child(icon(Icon::Undo, 12.0, false, th.peach_ink))
                            .child("Undo"),
                    ),
            );
        }

        if let Some((msg, reminder_kind, undo)) = active_toast {
            let mut toast = div()
                .id("floating-toast")
                .relative()
                .max_w(th.sz(420.0))
                .px(th.sz(12.0))
                .py(th.sz(8.0))
                .rounded(px(10.0))
                .bg(th.popover_bg)
                .border_1()
                .border_color(with_alpha(th.mauve, 0.40))
                .shadow(th.popover_shadow())
                .flex()
                .items_center()
                .gap(th.sz(10.0));

            if let Some(kind) = reminder_kind {
                let cat = rs::with(|st| st.settings.remind_cat);
                let dpr = window.scale_factor();
                toast = toast
                    .cursor(CursorStyle::PointingHand)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toast = None;
                        cx.notify();
                    }));
                if let Some(img_rc) =
                    crate::app::reminders::reminder_icon_image(cat, kind, 56.0, dpr, th.dark)
                {
                    toast = toast.child(
                        gpui::img(img_rc)
                            .flex_none()
                            .w(px(56.0))
                            .h(px(56.0))
                            .object_fit(gpui::ObjectFit::Contain),
                    );
                }
                toast = toast.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(th.sz(12.5))
                        .line_height(th.sz(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .child(msg),
                );
                if self.web_shown().is_some() {
                    toast = toast.child(crate::views::web::lies_above(self, 10.0));
                }
            } else {
                toast = toast
                    .child(icon(Icon::Info, 14.0, false, th.mauve_ink))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(th.sz(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.text)
                            .child(msg),
                    );
                if let Some(undo) = undo {
                    toast = toast.child(
                        div()
                            .id("undo-toast")
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(th.sz(9.0))
                            .py(th.sz(3.0))
                            .rounded(px(6.0))
                            .bg(with_alpha(th.mauve, 0.16))
                            .hover(|s| s.bg(with_alpha(th.mauve, 0.26)))
                            .cursor(CursorStyle::PointingHand)
                            .text_size(th.sz(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.mauve_ink)
                            .on_click(cx.listener(move |this, _, _, cx| match undo.clone() {
                                ToastUndo::Card(card) => this.undo_added_card(card, cx),
                                ToastUndo::Edit(edit) => this.undo_edit(edit, cx),
                            }))
                            .child(icon(Icon::Undo, 12.0, false, th.mauve_ink))
                            .child("Undo"),
                    );
                }
            }

            stack = stack.child(toast);
        }

        Some(stack)
    }
}
