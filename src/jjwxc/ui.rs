//! The JJWXC window: sign in (email and password, JJWXC's new-device code,
//! or JJWXC's own page for anything else), pick a book by ID or link, tick
//! chapters, download. Chapters already in the book show ticked and greyed:
//! the book only grows, rebuilt in place with its place, stats and read mark
//! moved to its new Library id.

use super::client::{Novel, parse_novel_id};
use super::epub::Heading;
use super::store::{BookState, Store};
use super::worker::{Built, CodePrompt, Event, Task, Worker, thumbnail};
use crate::{App, BatchMode, palette};
use eframe::egui::{self, RichText};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

#[derive(Default, PartialEq)]
enum Step {
    #[default]
    Checking,
    SignIn,
    Code,
    Page,
    BookId,
    Loading,
    Pick,
    Downloading,
    Done,
    Unavailable(String),
}

#[derive(Default)]
pub struct JjState {
    pub open: bool,
    worker: Option<Worker>,
    step: Step,
    notice: Option<String>,
    email: String,
    password: String,
    busy: bool,
    error: Option<String>,
    prompt: CodePrompt,
    code: String,
    code_status: Option<String>,
    countdown: Option<u32>,
    code_sent: bool,
    book_input: String,
    /// The novels downloaded before whose books are in the Library, the
    /// one changed last first.
    mine: Vec<BookState>,
    /// Their covers by novel id, loaded when first shown (`None`: none saved).
    covers: HashMap<String, Option<egui::TextureHandle>>,
    novel: Option<Novel>,
    cover: Option<egui::TextureHandle>,
    /// The novel's state, when its book is in the Library.
    in_library: Option<BookState>,
    selected: BTreeSet<u32>,
    /// Put the author's notes (作者有话说) in the book: the book's own
    /// choice when it is in the Library, else the last one made.
    notes: bool,
    progress: Option<(usize, usize, String)>,
    done: Option<(String, bool, Option<PathBuf>)>,
    /// Books written, to analyse into the Library: path, and new (or else rebuilt).
    library: Vec<(PathBuf, bool)>,
}

impl JjState {
    fn push(&mut self, ctx: &egui::Context, t: Task) {
        self.worker
            .get_or_insert_with(|| Worker::start(ctx))
            .push(t);
    }

    fn downloading(&self) -> bool {
        matches!(self.step, Step::Downloading)
    }
}

impl App {
    pub(crate) fn jj_open(&mut self, ctx: &egui::Context) {
        let s = &mut self.jj;
        s.open = true;
        if s.worker.is_none() || matches!(s.step, Step::Unavailable(_)) {
            s.step = Step::Checking;
            s.push(ctx, Task::Open);
        }
        if s.step == Step::Done {
            s.step = Step::BookId;
        }
        self.jj_refresh_mine();
    }

    /// Escape: back a step, or close.
    pub(crate) fn jj_close(&mut self, ctx: &egui::Context) {
        let s = &mut self.jj;
        match s.step {
            Step::Pick => s.step = Step::BookId,
            Step::Code | Step::Page => {
                s.step = Step::SignIn;
                s.push(ctx, Task::BackToSignIn);
            }
            Step::Downloading | Step::Loading => {}
            _ => s.open = false,
        }
    }

    fn jj_entry(&self, path: &std::path::Path) -> Option<&hanstat::history::Entry> {
        self.history
            .entries
            .iter()
            .find(|e| crate::duchinese::store::same_file(&e.path, path))
    }

    fn jj_refresh_mine(&mut self) {
        self.jj.mine = Store::new()
            .all_states()
            .into_iter()
            .filter(|s| self.jj_entry(&s.path).is_some())
            .collect();
    }

    /// Every frame: the worker's events, and books waiting to be analysed.
    pub(crate) fn jj_tick(&mut self, ctx: &egui::Context) {
        let events: Vec<Event> = match &self.jj.worker {
            Some(w) => w.rx.try_iter().collect(),
            None => Vec::new(),
        };
        for e in events {
            self.jj_event(e, ctx);
        }
        if !self.jj.library.is_empty()
            && self
                .batch
                .as_ref()
                .is_none_or(|b| b.mode == BatchMode::Auto)
        {
            let (path, new) = self.jj.library.remove(0);
            let item = match self.jj_entry(&path) {
                Some(e) if !new => App::library_item(e),
                _ => self.batch_item(crate::file_name(&path), path, self.default_segmenter),
            };
            let mode = if new {
                BatchMode::Open
            } else {
                BatchMode::Refresh
            };
            self.start_batch(vec![item], None, mode, ctx);
        }
    }

    fn jj_event(&mut self, e: Event, ctx: &egui::Context) {
        let s = &mut self.jj;
        match e {
            Event::Unavailable(m) => {
                s.busy = false;
                s.step = Step::Unavailable(m);
            }
            Event::SignIn(notice) => {
                s.busy = false;
                // A late "expired" only matters if nothing else was started.
                if matches!(
                    s.step,
                    Step::Checking | Step::BookId | Step::SignIn | Step::Page | Step::Code
                ) {
                    s.step = Step::SignIn;
                    s.notice = notice;
                }
            }
            Event::SignedIn => {
                s.busy = false;
                s.error = None;
                s.password.clear();
                if matches!(
                    s.step,
                    Step::Checking | Step::SignIn | Step::Code | Step::Page
                ) {
                    s.step = Step::BookId;
                }
            }
            Event::SignInFailed(m) => {
                s.busy = false;
                s.password.clear();
                s.error = Some(m);
            }
            Event::Code(p) => {
                s.busy = false;
                s.error = p.error.clone();
                s.prompt = p;
                s.code.clear();
                s.code_status = None;
                s.code_sent = false;
                s.countdown = None;
                s.step = Step::Code;
            }
            Event::CodeState {
                countdown,
                status,
                error,
            } => {
                if s.step != Step::Code {
                    return;
                }
                s.countdown = countdown;
                if let Some(st) = status {
                    if st == "Code sent." {
                        s.code_sent = true;
                        s.error = None;
                    }
                    s.code_status = Some(st);
                }
                if let Some(e) = error {
                    s.busy = false;
                    s.code.clear();
                    s.code_status = None;
                    s.error = Some(e);
                }
            }
            Event::Page => {
                s.busy = false;
                s.step = Step::Page;
            }
            Event::Novel(r) => {
                if s.step != Step::Loading {
                    return;
                }
                match r {
                    Ok((novel, cover)) => {
                        s.cover = cover.map(|c| {
                            ctx.load_texture("jjwxc-cover", c, egui::TextureOptions::LINEAR)
                        });
                        s.selected.clear();
                        s.novel = Some(novel);
                        s.step = Step::Pick;
                        self.jj_find_state();
                    }
                    Err(m) => {
                        s.error = Some(m);
                        s.step = Step::BookId;
                    }
                }
            }
            Event::Progress { done, total, label } => s.progress = Some((done, total, label)),
            Event::Finished {
                built,
                message,
                problem,
                sign_in,
            } => {
                s.progress = None;
                let path = built.as_ref().map(|b| b.path.clone());
                if let Some(b) = built {
                    self.jj_built(b, ctx);
                }
                let s = &mut self.jj;
                if sign_in {
                    s.notice = Some(message);
                    s.step = Step::SignIn;
                    s.push(ctx, Task::BackToSignIn);
                } else {
                    s.done = Some((message, problem, path));
                    s.step = Step::Done;
                }
                self.jj_refresh_mine();
            }
        }
    }

    /// The opened novel's state, when its book is in the Library.
    fn jj_find_state(&mut self) {
        let Some(n) = &self.jj.novel else {
            return;
        };
        let state = Store::new()
            .state(&n.id)
            .filter(|st| self.jj_entry(&st.path).is_some());
        if let Some(st) = &state {
            self.jj.notes = st.notes;
        }
        self.jj.in_library = state;
    }

    /// A book written: move what hangs on its old Library id to the new one,
    /// and analyse it.
    fn jj_built(&mut self, b: Built, ctx: &egui::Context) {
        let old = self.jj_entry(&b.path).map(|e| e.id.clone());
        match (&old, &b.before) {
            (Some(old), Some((_, spine))) if *old != b.id => {
                let spine = spine.clone();
                self.du_rekey(old, &b.id, &spine, ctx);
                self.jj.library.push((b.path, false));
            }
            (Some(_), _) => self.jj.library.push((b.path, false)),
            (None, _) => self.jj.library.push((b.path, true)),
        }
    }

    pub(crate) fn jj_window(&mut self, ctx: &egui::Context) {
        if !self.jj.open {
            return;
        }
        let mut open = true;
        let max_inner = palette::popup_max_inner(ctx, palette::popup_bounds(ctx));
        let mut read: Option<PathBuf> = None;
        palette::popup_window(ctx, "Add from JJWXC · 晋江文学城")
            .id(egui::Id::unique(super::WINDOW_ID))
            .open(&mut open)
            .collapsible(false)
            // Sized for the chapter list from the start: egui keeps a window's
            // first size, and the sign-in form comes first.
            .default_size(egui::vec2(
                560.0_f32.min(max_inner.x),
                (max_inner.y * 0.85).min(860.0),
            ))
            .show(ctx, |ui| {
                let s = &mut self.jj;
                match &s.step {
                    Step::Checking => {
                        ui.horizontal(|ui| {
                            palette::spinner(ui);
                            ui.label("Checking your sign-in…");
                        });
                    }
                    Step::Unavailable(m) => {
                        ui.colored_label(palette::error(), m.as_str());
                        if ui.button("Try again").clicked() {
                            s.step = Step::Checking;
                            s.push(ctx, Task::Open);
                        }
                    }
                    Step::SignIn => sign_in(ui, ctx, s),
                    Step::Code => code(ui, ctx, s),
                    Step::Page => {
                        ui.label(RichText::new("Finish signing in").strong());
                        ui.label("JJWXC needs one more step on its own page, in the window that just opened: usually a captcha, where you click the characters it names in order. This one moves on once you're signed in.");
                        if ui.button("Cancel").clicked() {
                            s.step = Step::SignIn;
                            s.push(ctx, Task::BackToSignIn);
                        }
                    }
                    Step::BookId | Step::Loading => book_id(ui, ctx, s),
                    Step::Pick | Step::Downloading => chapters(ui, ctx, s),
                    Step::Done => {
                        if let Some((message, problem, path)) = &s.done {
                            if let Some(n) = &s.novel {
                                ui.label(RichText::new(&n.title).strong());
                            }
                            for line in message.lines() {
                                if *problem && !line.starts_with("Added") {
                                    ui.colored_label(palette::warn(), line);
                                } else {
                                    ui.label(line);
                                }
                            }
                            ui.add_space(6.0);
                            let path = path.clone();
                            ui.horizontal(|ui| {
                                if ui.button("Add another").clicked() {
                                    s.book_input.clear();
                                    s.error = None;
                                    s.step = Step::BookId;
                                }
                                if let Some(p) = path
                                    && ui.button(format!("{} Read", crate::icons::BOOK_OPEN)).on_hover_text("Open the book in the reader once it is in the Library").clicked()
                                {
                                    read = Some(p);
                                }
                            });
                        }
                    }
                }
            });
        if let Some(p) = read {
            match self
                .jj_entry(&p)
                .map(|e| (e.id.clone(), e.stats.variant == "Traditional"))
            {
                Some((id, traditional)) => {
                    match crate::reader::Reader::open(&p, Some(&id), traditional, ctx) {
                        Ok(r) => {
                            self.reader = Some(r);
                            self.jj.open = false;
                        }
                        Err(e) => self.set_error("reader", e),
                    }
                }
                None => {
                    self.toast = Some((
                        "The book is still being added to the Library".into(),
                        ctx.input(|i| i.time) + 4.0,
                    ));
                }
            }
        }
        if !open {
            if self.jj.downloading() {
                // Keeps going: reopening shows it.
                self.jj.open = false;
            } else {
                self.jj_close(ctx);
                self.jj.open = false;
            }
        }
    }
}

fn sign_in(ui: &mut egui::Ui, ctx: &egui::Context, s: &mut JjState) {
    ui.label(RichText::new("Sign in to JJWXC").strong());
    if let Some(n) = &s.notice {
        ui.label(RichText::new(n).color(palette::weak()));
    }
    let mut submit = false;
    ui.add_enabled_ui(!s.busy, |ui| {
        ui.add(
            egui::TextEdit::singleline(&mut s.email)
                .hint_text("Email")
                .desired_width(f32::INFINITY),
        );
        let pw = ui.add(
            egui::TextEdit::singleline(&mut s.password)
                .password(true)
                .hint_text("Password")
                .desired_width(f32::INFINITY),
        );
        submit = pw.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    });
    ui.label(
        RichText::new(format!(
            "Signing in accepts JJWXC’s user agreement and privacy policy. Your password goes to jjwxc.net only; the session it gives back stays on this computer, kept {}.",
            crate::secret::where_kept()
        ))
        .small()
        .color(palette::weak()),
    );
    let ready = !s.email.trim().is_empty() && !s.password.is_empty() && !s.busy;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                ready,
                egui::Button::new(if s.busy { "Signing in…" } else { "Sign in" }),
            )
            .clicked()
        {
            submit = true;
        }
        if s.busy {
            palette::spinner(ui);
        }
        if ui
            .add_enabled(!s.busy, egui::Button::new("Use JJWXC's page"))
            .on_hover_text("Sign in on JJWXC's own page instead (QQ, Weibo, phone…)")
            .clicked()
        {
            s.push(ctx, Task::ShowPage);
        }
    });
    if submit && ready {
        s.busy = true;
        s.error = None;
        let password = std::mem::take(&mut s.password);
        s.push(
            ctx,
            Task::SignIn {
                email: s.email.trim().to_owned(),
                password,
            },
        );
    }
    if let Some(e) = &s.error {
        ui.colored_label(palette::error(), e);
    }
}

fn code(ui: &mut egui::Ui, ctx: &egui::Context, s: &mut JjState) {
    ui.label(RichText::new("Confirm it’s you").strong());
    let where_ = if s.prompt.target.is_empty() {
        if s.prompt.via_phone {
            "your phone"
        } else {
            "your email"
        }
        .to_owned()
    } else {
        s.prompt.target.clone()
    };
    ui.label(format!(
        "JJWXC wants to confirm this new device. Click Send code, then enter the code it {} {where_}.",
        if s.prompt.via_phone { "texts to" } else { "emails to" }
    ));
    let mut verify = false;
    ui.horizontal(|ui| {
        let r = ui.add_enabled(
            !s.busy,
            egui::TextEdit::singleline(&mut s.code)
                .hint_text("Code")
                .desired_width(140.0),
        );
        s.code.retain(|c| !c.is_whitespace());
        s.code.truncate(12);
        verify = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let label = match s.countdown {
            Some(n) => format!("Resend in {n}s"),
            None if s.code_sent => "Resend".to_owned(),
            None => "Send code".to_owned(),
        };
        if ui
            .add_enabled(!s.busy && s.countdown.is_none(), egui::Button::new(label))
            .clicked()
        {
            s.error = None;
            s.push(ctx, Task::SendCode);
        }
    });
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !s.busy && !s.code.is_empty(),
                egui::Button::new(if s.busy { "Verifying…" } else { "Verify" }),
            )
            .clicked()
        {
            verify = true;
        }
        if s.busy {
            palette::spinner(ui);
        }
        if ui
            .add_enabled(!s.busy, egui::Button::new("Cancel"))
            .clicked()
        {
            s.step = Step::SignIn;
            s.push(ctx, Task::BackToSignIn);
        }
        if ui
            .add_enabled(!s.busy, egui::Button::new("Open JJWXC page"))
            .clicked()
        {
            s.push(ctx, Task::ShowPage);
        }
    });
    if verify && !s.busy && !s.code.is_empty() {
        s.busy = true;
        s.error = None;
        s.code_status = None;
        s.push(
            ctx,
            Task::Verify {
                code: s.code.clone(),
            },
        );
    }
    if let Some(st) = &s.code_status {
        ui.label(RichText::new(st).small().color(palette::weak()));
    }
    if let Some(e) = &s.error {
        ui.colored_label(palette::error(), e);
    }
}

fn book_id(ui: &mut egui::Ui, ctx: &egui::Context, s: &mut JjState) {
    let loading = s.step == Step::Loading;
    let parsed = parse_novel_id(&s.book_input);
    let mut go: Option<String> = None;

    ui.add_space(4.0);
    ui.label(palette::bold_text("Download a book", 18.0));
    ui.label(
        RichText::new(
            "Paste a book ID or a link to its jjwxc.net page, then choose its chapters. \
             VIP chapters you bought download too.",
        )
        .color(palette::weak()),
    );
    ui.add_space(10.0);
    ui.add_enabled_ui(!loading, |ui| {
        ui.horizontal(|ui| {
            let next_w = 84.0;
            let r = ui.add(
                egui::TextEdit::singleline(&mut s.book_input)
                    .hint_text("Book ID, e.g. 5555568, or a jjwxc.net link")
                    .margin(egui::vec2(10.0, 7.0))
                    .desired_width(ui.available_width() - next_w - ui.spacing().item_spacing.x),
            );
            if s.book_input.is_empty() && ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                go = parsed.clone();
            }
            let next = ui.add_enabled_ui(parsed.is_some(), |ui| {
                // As tall as the field beside it.
                ui.spacing_mut().button_padding = egui::vec2(16.0, 7.0);
                crate::home::primary_compact(ui, "Next")
            });
            if next.inner.clicked() {
                go = parsed.clone();
            }
        });
    });
    if loading {
        ui.horizontal(|ui| {
            palette::spinner(ui);
            ui.label(RichText::new("Loading the book…").color(palette::weak()));
        });
    }
    if let Some(e) = &s.error {
        ui.colored_label(palette::error(), e);
    }

    // The books downloaded before, as covers, above a footer with the sign-in.
    ui.add_space(18.0);
    let footer_h = ui.spacing().interact_size.y + 14.0;
    let list_h = (ui.available_height() - footer_h).max(160.0);
    if s.mine.is_empty() {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), list_h),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.add_space((list_h * 0.3).min(120.0));
                ui.label(
                    crate::icons::glyph(ctx, crate::icons::BOOKS, false)
                        .size(40.0)
                        .color(palette::weak()),
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Your JJWXC books").strong());
                ui.label(
                    RichText::new("Books you download show up here, to add chapters to later.")
                        .color(palette::weak()),
                );
            },
        );
    } else {
        ui.horizontal(|ui| {
            ui.label(palette::bold_text("Your JJWXC books", 15.0));
            ui.label(RichText::new(s.mine.len().to_string()).color(palette::weak()));
        });
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .max_height(list_h - 30.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(id) = shelf(ui, ctx, s, loading) {
                    go = Some(id);
                }
            });
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.label(crate::icons::rich(
            ui,
            RichText::new(format!("{} Signed in to JJWXC", crate::icons::USER))
                .color(palette::weak()),
        ));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(!loading, egui::Button::new("Sign out"))
                .on_hover_text("Forget the JJWXC sign-in on this computer")
                .clicked()
            {
                s.push(ctx, Task::SignOut);
            }
        });
    });

    if let Some(id) = go {
        s.error = None;
        s.step = Step::Loading;
        s.push(ctx, Task::LoadNovel(id));
    }
}

/// The downloaded books as a grid of cover cards; the one clicked.
fn shelf(ui: &mut egui::Ui, ctx: &egui::Context, s: &mut JjState, loading: bool) -> Option<String> {
    const GAP: f32 = 18.0;
    const MIN_W: f32 = 112.0;
    let avail = ui.available_width() - 4.0;
    let cols = (((avail + GAP) / (MIN_W + GAP)).floor() as usize).max(1);
    let card_w = ((avail - GAP * (cols - 1) as f32) / cols as f32).min(150.0);
    let cover_h = (card_w * 1.45).round();
    let text_w = card_w;
    let mut clicked = None;
    let c = palette::cat();
    for row in s.mine.chunks(cols) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for b in row {
                let tex = s
                    .covers
                    .entry(b.novel_id.clone())
                    .or_insert_with(|| {
                        let img = Store::new()
                            .cover(&b.novel_id)
                            .and_then(|x| thumbnail(&x))?;
                        Some(ctx.load_texture(
                            format!("jjwxc-cover-{}", b.novel_id),
                            img,
                            egui::TextureOptions::LINEAR,
                        ))
                    })
                    .clone();
                let author = if b.author.trim().is_empty() {
                    "JJWXC"
                } else {
                    b.author.trim()
                };
                let n = b.chapters.len();
                let title = {
                    let mut job = egui::text::LayoutJob::simple(
                        b.title.clone(),
                        palette::bold(14.0),
                        c.text,
                        text_w,
                    );
                    job.wrap.max_rows = 2;
                    job.wrap.break_anywhere = true;
                    ui.painter().layout_job(job)
                };
                let line = |text: String| {
                    let mut job = egui::text::LayoutJob::simple(
                        text,
                        egui::FontId::proportional(12.5),
                        palette::weak(),
                        text_w,
                    );
                    job.wrap.max_rows = 1;
                    job.wrap.break_anywhere = true;
                    ui.painter().layout_job(job)
                };
                let author_g = line(author.to_owned());
                let count_g = line(format!("{n} chapter{}", if n == 1 { "" } else { "s" }));
                let text_h = title.size().y + author_g.size().y + count_g.size().y + 14.0;
                let (rect, r) = ui.allocate_exact_size(
                    egui::vec2(card_w, cover_h + text_h),
                    if loading {
                        egui::Sense::hover()
                    } else {
                        egui::Sense::click()
                    },
                );
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !loading, &b.title));
                let hovered = r.hovered() && !loading;
                let lift = ctx.animate_bool_with_time(r.id.with("lift"), hovered, 0.12);
                let cover = egui::Rect::from_min_size(
                    rect.min - egui::vec2(0.0, 3.0 * lift),
                    egui::vec2(card_w, cover_h),
                );
                if ui.is_rect_visible(rect) {
                    crate::home::paint_cover(ui, cover, tex.as_ref(), &b.title, &b.novel_id, lift);
                    if lift > 0.0 {
                        // "Add chapters" on the cover's foot while hovered.
                        let p = ui.painter();
                        let g =
                            p.layout_no_wrap("Add chapters".into(), palette::bold(12.5), c.crust);
                        let pill = egui::Rect::from_center_size(
                            egui::pos2(cover.center().x, cover.bottom() - 12.0 - g.size().y / 2.0),
                            g.size() + egui::vec2(20.0, 8.0),
                        );
                        let a = (lift * 255.0) as u8;
                        p.rect_filled(
                            pill,
                            egui::CornerRadius::same(255),
                            c.mauve.gamma_multiply_u8(a),
                        );
                        p.galley(
                            pill.center() - g.size() / 2.0,
                            g,
                            c.crust.gamma_multiply_u8(a),
                        );
                    }
                    let p = ui.painter();
                    let mut y = rect.min.y + cover_h + 8.0;
                    let title_color = if hovered { c.mauve } else { c.text };
                    let title_h = title.size().y;
                    p.galley(egui::pos2(rect.min.x, y), title, title_color);
                    y += title_h + 2.0;
                    let author_h = author_g.size().y;
                    p.galley(egui::pos2(rect.min.x, y), author_g, palette::weak());
                    y += author_h;
                    p.galley(egui::pos2(rect.min.x, y), count_g, palette::weak());
                }
                if r.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("{}\nAdd chapters", b.title))
                    .clicked()
                {
                    clicked = Some(b.novel_id.clone());
                }
            }
        });
        ui.add_space(GAP);
    }
    clicked
}

fn chapters(ui: &mut egui::Ui, ctx: &egui::Context, s: &mut JjState) {
    let Some(novel) = s.novel.clone() else {
        s.step = Step::BookId;
        return;
    };
    let downloading = s.downloading();
    let in_book: HashSet<u32> = s
        .in_library
        .as_ref()
        .map(|st| st.chapters.iter().copied().collect())
        .unwrap_or_default();
    let selectable: Vec<u32> = novel
        .chapters
        .iter()
        .filter(|c| c.available && !in_book.contains(&c.number))
        .map(|c| c.number)
        .collect();
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !downloading,
                egui::Button::new(format!("{} Back", crate::icons::ARROW_U_UP_LEFT)),
            )
            .clicked()
        {
            s.step = Step::BookId;
        }
        if let Some(t) = &s.cover {
            ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(48.0, 66.0)));
        }
        ui.vertical(|ui| {
            ui.label(RichText::new(&novel.title).strong().size(16.0));
            if !novel.author.trim().is_empty() {
                ui.label(RichText::new(&novel.author).color(palette::weak()));
            }
            let vip = novel.chapters.iter().filter(|c| c.vip).count();
            let mut facts = vec![format!("{} chapters", novel.chapters.len())];
            if vip > 0 {
                facts.push(format!("{vip} VIP"));
            }
            if !novel.status.trim().is_empty() {
                facts.push(novel.status.clone());
            }
            if !in_book.is_empty() {
                facts.push(format!("{} in book", in_book.len()));
            }
            ui.label(
                RichText::new(facts.join(" · "))
                    .small()
                    .color(palette::weak()),
            );
        });
    });
    ui.separator();
    if downloading {
        match &s.progress {
            Some((done, total, label)) if *total > 0 => {
                ui.label(
                    RichText::new(format!("Downloading {} of {total}", (done + 1).min(*total)))
                        .strong(),
                );
                ui.add(egui::ProgressBar::new(*done as f32 / *total as f32));
                ui.label(RichText::new(label).small().color(palette::weak()));
            }
            _ => {
                ui.horizontal(|ui| {
                    palette::spinner(ui);
                    ui.label("Preparing…");
                });
            }
        }
        ui.label(
            RichText::new("VIP chapters load one at a time to stay gentle on JJWXC. Stopping keeps what’s done.")
                .small()
                .color(palette::weak()),
        );
        let stopping = s
            .worker
            .as_ref()
            .is_some_and(|w| w.stop.load(Ordering::Relaxed));
        if ui
            .add_enabled(
                !stopping,
                egui::Button::new(if stopping {
                    "Stopping after this chapter…"
                } else {
                    "Stop"
                }),
            )
            .clicked()
            && let Some(w) = &s.worker
        {
            w.stop.store(true, Ordering::Relaxed);
        }
        return;
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{} selected", s.selected.len())).color(palette::weak()));
        if ui
            .add_enabled(!selectable.is_empty(), egui::Button::new("All"))
            .clicked()
        {
            s.selected = selectable.iter().copied().collect();
        }
        if ui
            .add_enabled(!s.selected.is_empty(), egui::Button::new("None"))
            .clicked()
        {
            s.selected.clear();
        }
    });
    let row_h = ui.text_style_height(&egui::TextStyle::Body) * 2.0 + 8.0;
    let list_h = (ui.available_height() - 60.0).max(200.0);
    egui::ScrollArea::vertical()
        .max_height(list_h)
        .auto_shrink([false, true])
        .show_rows(ui, row_h, novel.chapters.len(), |ui, range| {
            for c in &novel.chapters[range] {
                let owned = in_book.contains(&c.number);
                let enabled = c.available && !owned;
                let mut checked = owned || s.selected.contains(&c.number);
                let h = Heading::of(c);
                let title = match &h.label {
                    Some(l) => format!("{l}　{}", h.title),
                    None => h.title.clone(),
                };
                let mut details = Vec::new();
                if let Some(sub) = &h.subtitle {
                    details.push(sub.clone());
                }
                if c.words > 0 {
                    details.push(format!("{} 字", c.words));
                }
                ui.horizontal(|ui| {
                    ui.set_min_height(row_h - 4.0);
                    let r = ui.add_enabled(enabled, egui::Checkbox::without_text(&mut checked));
                    if r.changed() {
                        if checked {
                            s.selected.insert(c.number);
                        } else {
                            s.selected.remove(&c.number);
                        }
                    }
                    ui.vertical(|ui| {
                        let mut t = RichText::new(title);
                        if !enabled {
                            t = t.color(palette::weak());
                        }
                        ui.add(egui::Label::new(t).truncate());
                        if !details.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(details.join(" · "))
                                        .small()
                                        .color(palette::weak()),
                                )
                                .truncate(),
                            );
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if owned {
                            ui.label(RichText::new("In book").small().color(palette::good()));
                        } else if !c.available {
                            ui.label(RichText::new("Locked").small().color(palette::weak()));
                        } else if c.vip {
                            ui.label(RichText::new("VIP").small().color(palette::warn()));
                        }
                    });
                });
            }
        });
    ui.separator();
    ui.checkbox(&mut s.notes, "Include the author’s notes (作者有话说)")
        .on_hover_text(
            "Set apart after each chapter. They never count toward the book’s length or your reading stats.",
        );
    let n = s.selected.len();
    let plural = if n == 1 { "" } else { "s" };
    let notes_changed = s.in_library.as_ref().is_some_and(|st| st.notes != s.notes);
    let label = if n == 0 && notes_changed {
        if s.notes {
            "Add the author’s notes to the book".to_owned()
        } else {
            "Take the author’s notes out of the book".to_owned()
        }
    } else if n == 0 && selectable.is_empty() {
        "Every chapter is in the book".to_owned()
    } else if n == 0 {
        "Select chapters".to_owned()
    } else if in_book.is_empty() {
        format!("Download {n} chapter{plural}")
    } else {
        format!("Add {n} chapter{plural} to the book")
    };
    if ui
        .add_enabled(
            n > 0 || notes_changed,
            egui::Button::new(label).min_size(egui::vec2(ui.available_width(), 0.0)),
        )
        .clicked()
    {
        let chosen: Vec<u32> = s.selected.iter().copied().collect();
        let folder = Store::books_folder();
        if let Some(w) = &s.worker {
            w.stop.store(false, Ordering::Relaxed);
        }
        s.progress = None;
        s.step = Step::Downloading;
        s.push(
            ctx,
            Task::Download {
                novel: Box::new(novel),
                chosen,
                previous: s.in_library.clone().map(Box::new),
                folder,
                notes: s.notes,
            },
        );
    }
}
