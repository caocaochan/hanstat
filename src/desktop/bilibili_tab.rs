//! Bilibili Manga in the Comics tab: what is looked at, the page out of sight
//! that brings it, and the open chapter (docs/comics-plan.md §8). Drawing is
//! in `views/bilibili.rs`; the site itself is known only to
//! `hanstat_comics::bilibili`.

use crate::app::{PopupSource, Route, YeduApp};
use crate::comic_reader::{GROWN, panel_zoom};
use crate::text_input::TextInput;
use crate::views::reader::LookupAnchor;
use crate::web_tab::{Kind, OpenPage, Section, profile};
use crate::web_view::{self, Event, Role, Taken, WebPage};
use gpui::{
    AppContext, Bounds, Context, Entity, ListAlignment, ListOffset, ListState, Pixels, Point,
    RenderImage, Window, px, size,
};
use hanstat::comics::shelf;
use hanstat_comics::bilibili::{
    self, Browse, Do, Gate, Going, Next, Order, Place, Reader, Row, Said, Screen, Theme,
};
use hanstat_comics::bubbles::{self, Bubble};
use hanstat_comics::pages::View as Closer;
use hanstat_comics::panels;
use hanstat_comics::store::SiteChapter;
use hanstat_reading_core::lang::Lang;
use image::Frame;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// Covers kept decoded.
const COVERS: usize = 160;
/// Fetched at once.
const FETCHES: usize = 6;
const LIMIT: u64 = 12 << 20;
/// Kept on the disk.
const DISK: u64 = 120 << 20;
/// A pressed chapter that has not opened by then never will.
const OPENS: i64 = 12_000;
const KEPT: Duration = Duration::from_secs(5 * 60);

struct Cover {
    image: Option<Arc<RenderImage>>,
    width: u32,
    /// Height for one of width, as it was cut.
    shape: f32,
    used: u64,
    fetching: bool,
    failed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Chapters,
    Settings,
    Account,
    More,
}

fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_millis() as i64)
}

/// The open chapter and what is drawn around it.
pub struct Chapter {
    pub reader: Reader,
    /// What stands in the way, once that is certain.
    pub gate: Option<Gate>,
    pub panel: Option<Panel>,
    /// The bars are wanted in full screen.
    pub bars: bool,
    pub slider: Bounds<Pixels>,
    pub sliding: bool,
    pub list: gpui::UniformListScrollHandle,
    /// Zoomed in on a panel, until the next click.
    near: bool,
    /// The address, until the page says so itself.
    url: String,
    theme: Theme,
}

impl Chapter {
    pub fn new(comic: &str, title: &str, url: &str, at: Option<(u32, f32)>, theme: Theme) -> Self {
        Self {
            reader: Reader::new(comic, title, at, false, now_ms()),
            gate: None,
            panel: None,
            bars: false,
            slider: Bounds::default(),
            sliding: false,
            list: gpui::UniformListScrollHandle::new(),
            near: false,
            url: url.to_owned(),
            theme,
        }
    }

    /// Whether the page is worth showing: a picture, or the site's own choices
    /// for a locked chapter.
    pub fn is_ready(&self) -> bool {
        self.gate == Some(Gate::Locked) || self.gate.is_none() && self.reader.is_shown()
    }

    /// `Bilibili · chapter 12`
    pub fn place(&self) -> String {
        self.reader.now.place_name()
    }
}

pub struct BiliTab {
    pub browse: Browse,
    finder: Option<WebPage>,
    /// The browser starts, to be told this.
    starting: Option<Order>,
    visits: u64,
    watching: bool,
    pub going: Vec<Going>,
    known: Vec<SiteChapter>,
    pub rows: Vec<Row>,
    /// The chapter to go on with.
    pub on: usize,
    /// Rows that are shown, in their order.
    pub shown: Vec<usize>,
    pub newest_first: bool,
    pub search: Entity<TextInput>,
    pub find: Entity<TextInput>,
    /// The country of *Popular*.
    pub popular: usize,
    pub featured: usize,
    /// All of the description.
    pub whole: bool,
    pub panel: Option<Panel>,
    /// The chapter that is being opened, by its place, and since when.
    pub awaiting: Option<(usize, i64)>,
    /// Open the right chapter as soon as they are known.
    read_now: bool,
    /// A chapter to return to after signing in.
    return_to: Option<String>,
    pub scroll: ListState,
    laid_out: (usize, u32),
    offsets: HashMap<Screen, ListOffset>,
    /// Text of the screen that can be looked up, in the window's coordinates.
    pub texts: Vec<Bubble>,
    covers: HashMap<String, Cover>,
    frame: u64,
    fetching: usize,
}

impl BiliTab {
    pub fn new(cx: &mut Context<YeduApp>) -> Self {
        let app = cx.entity().downgrade();
        let finding = app.clone();
        let glass = Some(crate::icons::Icon::MagnifyingGlass);
        let search = cx.new(|cx| {
            TextInput::new("Search Bilibili Manga", glass, cx).on_submit(
                move |typed, window, cx| {
                    let (app, typed) = (app.clone(), typed.trim().to_owned());
                    window.defer(cx, move |_, cx| {
                        let _ = app.update(cx, |app, cx| {
                            if !typed.is_empty() {
                                app.bili_go(Screen::Search(typed), cx);
                            }
                        });
                    });
                },
            )
        });
        let find = cx.new(|cx| {
            TextInput::new("Find a chapter", glass, cx).on_change(move |_, _, cx| {
                let app = finding.clone();
                cx.defer(move |cx| {
                    let _ = app.update(cx, |app, cx| app.choose_chapters(cx));
                });
            })
        });
        Self {
            browse: Browse::new(shelf().site_lists()),
            finder: None,
            starting: None,
            visits: 0,
            watching: false,
            going: Vec::new(),
            known: Vec::new(),
            rows: Vec::new(),
            on: 0,
            shown: Vec::new(),
            newest_first: false,
            search,
            find,
            popular: 0,
            featured: 0,
            whole: false,
            panel: None,
            awaiting: None,
            read_now: false,
            return_to: None,
            scroll: ListState::new(0, ListAlignment::Top, px(500.0)),
            laid_out: (0, 0),
            offsets: HashMap::new(),
            texts: Vec::new(),
            covers: HashMap::new(),
            frame: 0,
            fetching: 0,
        }
    }

    pub fn close_finder(&mut self) {
        self.finder = None;
        self.browse.closed();
    }

    /// Tells the list how many rows there are; it stays where it was.
    pub fn lay_out(&mut self, rows: usize, width: f32) {
        if self.laid_out != (rows, width as u32) {
            let at = self.scroll.logical_scroll_top();
            self.scroll.reset(rows);
            self.scroll.scroll_to(at);
            self.laid_out = (rows, width as u32);
        }
    }
}

fn cover_dir() -> std::path::PathBuf {
    let cache = hanstat::models::cache_dir();
    cache.join("comics-cache").join("site-covers")
}

/// A picture of the site, from the disk or the site.
fn fetch(url: &str) -> Option<Vec<u8>> {
    use sha2::Digest as _;
    use std::io::Read as _;
    let name: String = sha2::Sha256::digest(url.as_bytes())
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect();
    let file = cover_dir().join(name);
    if let Ok(bytes) = std::fs::read(&file) {
        return Some(bytes);
    }
    static HTTP: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    let http = HTTP.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .https_only(true)
            .build()
            .new_agent()
    });
    let mut answer = http.get(url).call().ok()?;
    let mut bytes = Vec::new();
    let body = answer.body_mut().as_reader();
    body.take(LIMIT).read_to_end(&mut bytes).ok()?;
    let _ = std::fs::create_dir_all(cover_dir());
    let _ = std::fs::write(&file, &bytes);
    Some(bytes)
}

/// Lets the oldest covers on the disk go.
fn trim_disk() {
    let files = std::fs::read_dir(cover_dir())
        .into_iter()
        .flatten()
        .flatten();
    let mut files: Vec<_> = files
        .filter_map(|f| {
            let about = f.metadata().ok()?;
            Some((about.modified().ok()?, about.len(), f.path()))
        })
        .collect();
    let mut all: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, size, path) in files {
        if all <= DISK {
            break;
        }
        let _ = std::fs::remove_file(path);
        all -= size;
    }
}

/// `shape`: height for one of width.
fn read_cover(url: &str, width: u32, shape: f32) -> Option<Arc<RenderImage>> {
    let url = bilibili::picture_url(url, width)?;
    let mut image = image::load_from_memory(&fetch(&url)?).ok()?.to_rgba8();
    // Cut to its place: what sticks out would be drawn.
    let (w, h) = image.dimensions();
    let cut_w = w.min((h as f32 / shape).ceil() as u32).max(1);
    let cut_h = h.min((w as f32 * shape).ceil() as u32).max(1);
    if (cut_w, cut_h) != (w, h) {
        let (x, y) = ((w - cut_w) / 2, (h - cut_h) / 2);
        image = image::imageops::crop_imm(&image, x, y, cut_w, cut_h).to_image();
    }
    for p in image.pixels_mut() {
        p.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![Frame::new(image)])))
}

impl YeduApp {
    pub fn bili_theme(&self) -> Theme {
        let t = self.effective_reader_theme();
        let hex = |c: u32| format!("#{:06x}", c & 0xff_ffff);
        Theme {
            dark: t.dark,
            desk: hex(t.desk),
            page: hex(t.page),
            bar: hex(t.bar),
            surface: hex(if t.dark { t.desk } else { t.bar }),
            text: hex(t.text),
            subtle: hex(t.subtle),
            muted: hex(t.muted),
            border: hex(t.muted),
            accent: hex(t.accent),
            on_accent: hex(t.page),
        }
    }

    // ----- browsing

    pub fn enter_bilibili(&mut self, cx: &mut Context<Self>) {
        self.bili.visits += 1;
        if !self.store.settings.comics_bilibili_noted {
            return;
        }
        self.reload_bili_history(cx);
        let order = self.bili.browse.enter(now_ms());
        self.order_bili(order, cx);
    }

    pub fn accept_bilibili(&mut self, cx: &mut Context<Self>) {
        self.store.settings.comics_bilibili_noted = true;
        let _ = self.store.settings.save();
        self.enter_bilibili(cx);
        cx.notify();
    }

    /// The page out of sight closes when nobody needs it for a while.
    pub fn leave_bilibili(&mut self, cx: &mut Context<Self>) {
        let tab = &mut self.bili;
        tab.visits += 1;
        tab.panel = None;
        (tab.awaiting, tab.read_now) = (None, false);
        let visit = tab.visits;
        for (_, cover) in tab.covers.drain() {
            self.comic_retired.extend(cover.image);
        }
        if self.bili.finder.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(KEPT).await;
            let _ = this.update(cx, |app, _| {
                if app.bili.visits == visit {
                    app.bili.close_finder();
                }
            });
        })
        .detach();
    }

    pub fn bili_go(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.move_bili(|b, now| b.go(screen, now), cx);
    }

    pub fn bili_back(&mut self, cx: &mut Context<Self>) {
        self.move_bili(|b, now| b.back(now), cx);
    }

    fn move_bili(
        &mut self,
        how: impl FnOnce(&mut Browse, i64) -> Option<Order>,
        cx: &mut Context<Self>,
    ) {
        self.close_all_popups();
        let tab = &mut self.bili;
        let (from, at) = (tab.browse.screen().clone(), tab.scroll.logical_scroll_top());
        let back = tab.browse.can_go_back();
        tab.offsets.insert(from, at);
        let order = how(&mut tab.browse, now_ms());
        // Going on begins at the top; going back is where it was.
        let returned = back && tab.browse.is_loading() == order.is_some();
        let at = tab.offsets.get(tab.browse.screen()).copied();
        tab.laid_out = (0, 0);
        tab.scroll.reset(0);
        tab.scroll
            .scroll_to(at.filter(|_| returned).unwrap_or_default());
        tab.panel = None;
        (tab.awaiting, tab.read_now, tab.whole) = (None, false, false);
        let words = match tab.browse.screen() {
            Screen::Search(words) => words.clone(),
            _ => String::new(),
        };
        tab.known.clear();
        tab.rows.clear();
        tab.shown.clear();
        tab.search.update(cx, |s, _| s.set_value(words));
        tab.find.update(cx, |s, _| s.set_value(""));
        self.reload_bili_history(cx);
        self.order_bili(order, cx);
        cx.notify();
    }

    pub fn bili_again(&mut self, cx: &mut Context<Self>) {
        let order = self.bili.browse.again(now_ms());
        self.order_bili(Some(order), cx);
        cx.notify();
    }

    pub fn bili_press(&mut self, what: Do, cx: &mut Context<Self>) {
        let order = self.bili.browse.press(what, now_ms());
        self.order_bili(order, cx);
        cx.notify();
    }

    /// The end of the list is near.
    pub fn bili_more(&mut self, cx: &mut Context<Self>) {
        let order = self.bili.browse.more(now_ms());
        self.order_bili(order, cx);
    }

    /// Tells the page out of sight, which is made when it is first needed.
    fn order_bili(&mut self, order: Option<Order>, cx: &mut Context<Self>) {
        let Some(order) = order else { return };
        self.watch_bili(cx);
        if let Some(page) = &self.bili.finder {
            match order {
                Order::Load(url) => page.load(&url),
                Order::Run(script) => page.run(&script),
            }
            return;
        }
        if self.bili.starting.replace(order).is_some() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let window = cx.update(|cx| cx.windows().first().copied()).ok().flatten();
            let Some(window) = window else { return };
            let parent = window.update(cx, |_, window, _| web_view::main_window(window));
            let (out, news) = async_channel::unbounded();
            let view = match parent {
                Ok(Some(parent)) => {
                    let role = Role::Hidden(bilibili::script(bilibili::Role::Hidden, None));
                    WebPage::new(parent, profile(), Taken::default(), role, out)
                }
                _ => return,
            };
            let made = this.update(cx, |app, cx| {
                let order = app.bili.starting.take();
                match view {
                    Ok(view) => {
                        app.bili.finder = Some(view);
                        app.order_bili(order, cx);
                        true
                    }
                    Err(e) => {
                        app.bili.browse.failed(e);
                        cx.notify();
                        false
                    }
                }
            });
            if !matches!(made, Ok(true)) {
                return;
            }
            while let Ok(event) = news.recv().await {
                let told = this.update(cx, |app, cx| app.finder_event(event, cx));
                if told.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn finder_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Message(json) => match bilibili::message(&json) {
                Some(Said::Page(page)) => {
                    let order = self.bili.browse.said(*page, now_ms());
                    self.order_bili(order, cx);
                    self.visited_on_bilibili(cx);
                }
                Some(Said::Open(url)) => self.open_pressed(url, cx),
                _ => return,
            },
            Event::NewWindow(url) => self.open_pressed(url, cx),
            Event::Here { url, .. } => self.bili.browse.arrived(&url),
            Event::Loaded(Err(why)) => self.bili.browse.failed(why),
            Event::Crashed => {
                self.bili.close_finder();
                self.bili
                    .browse
                    .failed("The browser stopped working.".into());
            }
            _ => return,
        }
        cx.notify();
    }

    fn open_pressed(&mut self, url: String, cx: &mut Context<Self>) {
        if self.bili.awaiting.take().is_none() {
            return;
        }
        if matches!(bilibili::place(&url), Some(Place::Chapter { .. })) {
            self.read_on_bilibili(url, None, cx);
        }
    }

    /// Looks now and then whether what is awaited came, or never will.
    fn watch_bili(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.bili.watching, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let go_on = this.update(cx, |app, cx| app.bili_tick(cx));
                if !matches!(go_on, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn bili_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let now = now_ms();
        let tab = &mut self.bili;
        let mut waits = tab.browse.is_loading();
        if waits {
            tab.browse.check(now);
            waits = tab.browse.is_loading();
            if !waits {
                // The chapter to read may have waited for a new list.
                self.choose_chapters(cx);
            }
        }
        let tab = &mut self.bili;
        let still = tab.browse.is_loading();
        if let Some((_, since)) = &mut tab.awaiting {
            waits = true;
            // It is pressed when its page is there.
            if still {
                *since = now;
            }
            if now - *since > OPENS {
                tab.awaiting = None;
                cx.notify();
                self.push_toast("Bilibili did not open this chapter. Try again.", cx);
            }
        }
        if let Some(page) = self.web.page.as_mut().filter(|p| p.failed.is_none())
            && let Some(c) = page.chapter_mut()
        {
            let next = c.reader.check(now);
            let gate = c.reader.gate(now);
            let seen = c.reader.is_shown() || gate.is_some();
            if c.gate != gate {
                c.gate = gate;
                cx.notify();
            }
            self.do_in_chapter(next, cx);
            self.keep_place(cx);
            waits |= !seen;
        }
        self.bili.watching = waits;
        waits
    }

    // ----- what was read

    /// A comic arrived: it is remembered, with how many chapters it has.
    fn visited_on_bilibili(&mut self, cx: &mut Context<Self>) {
        let Some(comic) = self.bili.browse.visited() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let id = comic.id.clone();
            let task = cx.background_executor().spawn(async move {
                let store = shelf().store()?;
                bilibili::visit(&store, &comic)
            });
            let before = task.await;
            let _ = this.update(cx, |app, cx| {
                if let Ok(before) = before {
                    app.bili.browse.saw(&id, before);
                }
                app.reload_bili_history(cx);
            });
        })
        .detach();
    }

    pub fn reload_bili_history(&mut self, cx: &mut Context<Self>) {
        let comic = match self.bili.browse.screen() {
            Screen::Comic(id) => Some(id.clone()),
            _ => None,
        };
        cx.spawn(async move |this, cx| {
            let asked = comic.clone();
            let task = cx.background_executor().spawn(async move {
                if !shelf().has_store() {
                    return Ok(Default::default());
                }
                let store = shelf().store()?;
                let known = match &asked {
                    Some(id) => store.site_chapters(bilibili::SITE, id)?,
                    None => Vec::new(),
                };
                Ok::<_, String>((bilibili::going(&store, 12)?, known))
            });
            let Ok((going, known)) = task.await else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                app.bili.going = going;
                let here = match app.bili.browse.screen() {
                    Screen::Comic(id) => Some(id),
                    _ => None,
                };
                if comic.as_ref() == here {
                    app.bili.known = known;
                    app.choose_chapters(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Which chapters are shown, after they, the search or the order changed.
    pub fn choose_chapters(&mut self, cx: &mut Context<Self>) {
        let find = self.bili.find.read(cx).value.clone();
        let tab = &mut self.bili;
        (tab.rows, tab.on) = tab.browse.chapters(&tab.known, now_ms());
        let rows = tab.rows.iter().enumerate();
        tab.shown = rows.filter(|r| r.1.is_found(&find)).map(|r| r.0).collect();
        if tab.newest_first {
            tab.shown.reverse();
        }
        // An older list may lack the chapter after the last one that was read.
        let sure = !tab.browse.is_loading() || tab.rows.get(tab.on).is_some_and(|r| !r.is_done());
        if tab.read_now && !tab.rows.is_empty() && sure {
            tab.read_now = false;
            let on = tab.on;
            self.open_bili_chapter(on, cx);
        }
        cx.notify();
    }

    /// From the featured comic: its page, and at once the right chapter.
    pub fn read_comic_now(&mut self, id: String, cx: &mut Context<Self>) {
        self.bili_go(Screen::Comic(id), cx);
        self.bili.read_now = true;
    }

    pub fn open_bili_chapter(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(row) = self.bili.rows.get(n) else {
            return;
        };
        let known = self.bili.known.iter();
        let known = known.clone().find(|k| Some(&k.id) == row.id.as_ref());
        if let (Some(k), Some(comic)) = (known, self.bili.browse.comic()) {
            let url = bilibili::chapter_url(&comic.card.id, &k.id);
            let at = (!k.finished).then_some((k.page, k.part));
            self.read_on_bilibili(url, at, cx);
            return;
        }
        self.bili.awaiting = Some((n, now_ms()));
        self.bili_press(Do::Chapter(n), cx);
    }

    /// From *Continue*: the comic's screen lies under the chapter.
    pub fn go_on_with(&mut self, going: &Going, cx: &mut Context<Self>) {
        self.bili_go(Screen::Comic(going.comic.id.clone()), cx);
        if going.chapter.finished {
            // The next one is known when the chapters are.
            self.bili.read_now = true;
            return;
        }
        let url = bilibili::chapter_url(&going.comic.id, &going.chapter.id);
        let at = Some((going.chapter.page, going.chapter.part));
        self.read_on_bilibili(url, at, cx);
    }

    pub fn mark_bili_read(&mut self, n: usize, read: bool, cx: &mut Context<Self>) {
        let row = self.bili.rows.get(n).cloned();
        let (Some(row), Some(comic)) = (row, self.bili.browse.comic()) else {
            return;
        };
        let comic = comic.card.id.clone();
        self.change_bili(move |s| bilibili::mark(s, &comic, &row, read), cx);
    }

    pub fn forget_bili_comic(&mut self, id: String, cx: &mut Context<Self>) {
        self.bili.panel = None;
        self.bili.browse.forget_comic(&id);
        self.change_bili(move |s| s.forget_site_comic(bilibili::SITE, &id), cx);
    }

    fn change_bili(
        &mut self,
        change: impl FnOnce(&hanstat_comics::store::Store) -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let task = cx
                .background_executor()
                .spawn(async move { shelf().store().and_then(|s| change(&s)) });
            let done = task.await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = done {
                    app.push_toast(e, cx);
                }
                app.reload_bili_history(cx);
            });
        })
        .detach();
    }

    // ----- a chapter

    fn read_on_bilibili(&mut self, url: String, at: Option<(u32, f32)>, cx: &mut Context<Self>) {
        let Some(Place::Chapter { comic, .. }) = bilibili::place(&url) else {
            return;
        };
        let title = self.bili.browse.comic().map(|c| c.card.title.clone());
        let title = title.unwrap_or_default();
        let theme = self.bili_theme();
        let chapter = Chapter::new(&comic, &title, &url, at, theme);
        self.show_bili_page(url, Kind::Chapter(Box::new(chapter)), cx);
    }

    fn show_bili_page(&mut self, url: String, kind: Kind, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let window = cx.update(|cx| cx.windows().first().copied()).ok().flatten();
            let Some(window) = window else { return };
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |app, cx| {
                    app.open_page(url, kind, window, cx);
                    app.watch_bili(cx);
                });
            });
        })
        .detach();
    }

    pub fn chapter_said(&mut self, said: Said, cx: &mut Context<Self>) {
        let theme = self.bili_theme();
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        let Some(c) = page.chapter_mut() else { return };
        match said {
            Said::Read(reading) => {
                let now = now_ms();
                let before = (c.reader.is_shown(), reading.url.clone());
                let next = c.reader.said(*reading, now);
                c.gate = c.reader.gate(now);
                if c.url != before.1 {
                    c.url = before.1;
                    c.near = false;
                    c.panel = None;
                }
                if !before.0 && c.reader.is_shown() && c.theme != theme {
                    page.view.run(&Do::Theme(theme.clone()).script());
                    if let Some(c) = page.chapter_mut() {
                        c.theme = theme;
                    }
                }
                self.do_in_chapter(next, cx);
                self.keep_place(cx);
                self.watch_bili(cx);
            }
            Said::Chapters(list, open) => {
                c.reader.heard(list, open);
                if let Some(at) = open {
                    c.list.scroll_to_item(at, gpui::ScrollStrategy::Center);
                }
            }
            Said::Settings(list) => c.reader.settings = list,
            Said::Click(x, y) => {
                let (area, scale) = (self.web.area, page.scale);
                let at = area.origin + gpui::point(gpui::px(x * scale), gpui::px(y * scale));
                self.click_in_chapter(at, cx);
                return;
            }
            _ => return,
        }
        cx.notify();
    }

    fn click_in_chapter(&mut self, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        if self.web_text_at(at).is_some() {
            self.web_lookup(at, true, cx);
            return;
        }
        // A click that closed the popup does nothing else.
        let closed = self.popup_dismissed_at.elapsed() < std::time::Duration::from_millis(400);
        if closed || self.leave_panel() {
            return;
        }
        let area = self.web.area;
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        let (x, y) = page.on_page(area, at);
        let known = page.frames().is_some();
        let panel = page.frames().and_then(|f| panels::frame_at(f, x, y));
        let screen = page.seen.as_ref().map(|v| (v.width, v.height));
        let sharp = page.sharp_until();
        if let Some((panel, screen)) = panel.zip(screen) {
            let to = Closer::on(panel, screen, screen, panel_zoom(sharp, 1.0));
            if to.scale >= GROWN
                && let Some(c) = page.chapter_mut()
            {
                c.near = true;
                let (x, y, scale) = (to.x, to.y, to.scale);
                self.tell_chapter(&Do::Zoom { x, y, scale });
                return;
            }
        }
        let across = (at.x - area.origin.x) / area.size.width.max(gpui::px(1.0));
        let strip = page.chapter().is_none_or(|c| c.reader.now.strip);
        // In the middle it was meant for a panel that is still being found.
        if !strip && (known || !(0.33..0.67).contains(&across)) {
            self.turn_chapter(if across > 0.5 { 1 } else { -1 }, true, cx);
        }
    }

    /// Back to whole pages; `false` when no panel is shown.
    fn leave_panel(&mut self) -> bool {
        let page = self.web.page.as_mut();
        let near = page
            .and_then(OpenPage::chapter_mut)
            .is_some_and(|c| std::mem::take(&mut c.near));
        if near {
            let (x, y, scale) = (0.0, 0.0, 1.0);
            self.tell_chapter(&Do::Zoom { x, y, scale });
        }
        near
    }

    fn do_in_chapter(&mut self, next: Next, cx: &mut Context<Self>) {
        let Some(page) = self.web.page.as_ref() else {
            return;
        };
        for script in &next.run {
            page.view.run(script);
        }
        if next.reload {
            page.view.reload();
            cx.notify();
        }
    }

    /// Writes down where the user is.
    fn keep_place(&mut self, cx: &mut Context<Self>) {
        let place = self.web.page.as_mut().and_then(OpenPage::chapter_mut);
        let Some(place) = place.and_then(|c| c.reader.progress(now_ms())) else {
            return;
        };
        cx.background_executor()
            .spawn(async move { shelf().store()?.read_site_chapter(&place) })
            .detach();
    }

    pub fn chapter_looked_up(&mut self) {
        let page = self.web.page.as_mut();
        if let Some(c) = page.and_then(OpenPage::chapter_mut) {
            c.reader.looked_up(now_ms());
        }
    }

    pub fn tell_chapter(&mut self, what: &Do) {
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        if let Some(c) = page.chapter_mut() {
            c.near &= matches!(
                what,
                Do::Zoom { .. } | Do::AskChapters | Do::AskSettings | Do::Theme(_)
            );
            page.view.run(&what.script());
        }
    }

    pub fn turn_chapter(&mut self, by: i32, side: bool, cx: &mut Context<Self>) {
        self.close_all_popups();
        let page = self.web.page.as_ref().and_then(OpenPage::chapter);
        // A strip is scrolled as it is; another page is seen whole.
        if page.is_some_and(|c| !c.reader.now.strip) {
            self.leave_panel();
        }
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        let script = page.chapter_mut().and_then(|c| match side {
            true => c.reader.side(by > 0),
            false => c.reader.step(by),
        });
        if let Some(script) = script {
            page.view.run(&script);
        }
        cx.notify();
    }

    pub fn next_chapter(&mut self, next: bool, cx: &mut Context<Self>) {
        self.close_all_popups();
        self.tell_chapter(&Do::NextChapter(next));
        cx.notify();
    }

    pub fn toggle_chapter_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        self.close_all_popups();
        let page = self.web.page.as_mut();
        let Some(c) = page.and_then(OpenPage::chapter_mut) else {
            return;
        };
        c.panel = (c.panel != Some(panel)).then_some(panel);
        let ask = match c.panel {
            Some(Panel::Chapters) => Some(Do::AskChapters),
            Some(Panel::Settings) => Some(Do::AskSettings),
            _ => None,
        };
        if let Some(ask) = ask {
            self.tell_chapter(&ask);
        }
        cx.notify();
    }

    pub fn choose_in_chapter(&mut self, name: String, option: String, cx: &mut Context<Self>) {
        self.tell_chapter(&Do::Choose(name, option));
        self.tell_chapter(&Do::AskSettings);
        cx.notify();
    }

    pub fn reload_chapter(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        if let Some(c) = page.chapter_mut() {
            c.reader.reloading(now_ms());
            (c.gate, c.panel) = (None, None);
        }
        page.failed = None;
        page.view.reload();
        self.watch_bili(cx);
        cx.notify();
    }

    /// Back to the comic's screen.
    pub fn close_chapter(&mut self, cx: &mut Context<Self>) {
        self.close_all_popups();
        let page = self.web.page.as_mut().and_then(OpenPage::chapter_mut);
        let place = page.and_then(|c| c.reader.last_place(now_ms()));
        let comic = self.web.page.as_ref().and_then(|p| p.chapter());
        let comic = comic.map(|c| c.reader.comic.clone());
        self.web.page = None;
        let full = std::mem::take(&mut self.web.full);
        if full {
            self.comic_full_screen = true;
        }
        if let Some(id) = comic.filter(|c| *self.bili.browse.screen() != Screen::Comic(c.clone())) {
            self.bili_go(Screen::Comic(id), cx);
        }
        match place {
            Some(place) => self.change_bili(move |s| s.read_site_chapter(&place), cx),
            None => self.reload_bili_history(cx),
        }
        cx.notify();
    }

    /// The site's own page of what is on the screen, in *Web*.
    pub fn open_original(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chapter = self.web.page.as_ref().filter(|p| p.chapter().is_some());
        let url = chapter.map_or_else(|| self.bili.browse.screen().url(), |p| p.url.clone());
        self.bili.panel = None;
        if chapter.is_some() {
            self.close_chapter(cx);
        }
        self.choose_section(Section::Web, window, cx);
        self.open_web(url, window, cx);
    }

    // ----- the account

    pub fn sign_in_to_bilibili(&mut self, cx: &mut Context<Self>) {
        self.bili.panel = None;
        let page = self.web.page.as_ref().filter(|p| p.chapter().is_some());
        self.bili.return_to = page.map(|p| p.url.clone());
        self.show_bili_page(bilibili::SIGN_IN.to_owned(), Kind::SignIn, cx);
    }

    pub fn cancel_sign_in(&mut self, cx: &mut Context<Self>) {
        self.web.page = None;
        if let Some(url) = self.bili.return_to.take() {
            self.read_on_bilibili(url, None, cx);
        }
        cx.notify();
    }

    pub fn bili_signed_in(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.web.page = None;
        let order = self.bili.browse.account_changed(now_ms());
        self.order_bili(Some(order), cx);
        self.push_toast("Signed in to Bilibili", cx);
        if let Some(url) = self.bili.return_to.take() {
            self.read_on_bilibili(url, None, cx);
        }
        cx.notify();
    }

    pub fn sign_out_of_bilibili(&mut self, cx: &mut Context<Self>) {
        self.bili.panel = None;
        let Some(page) = &self.bili.finder else {
            return;
        };
        page.clear_site(&[
            "https://manga.bilibili.com",
            "https://passport.bilibili.com",
            "https://www.bilibili.com",
        ]);
        self.push_toast("Signed out of Bilibili", cx);
        cx.spawn(async move |this, cx| {
            // The browser clears in its own time.
            cx.background_executor()
                .timer(Duration::from_millis(700))
                .await;
            let _ = this.update(cx, |app, cx| {
                let order = app.bili.browse.account_changed(now_ms());
                app.order_bili(Some(order), cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn follow_on_bilibili(&mut self, yes: bool, cx: &mut Context<Self>) {
        if self.bili.browse.signed_in() == Some(false) {
            self.sign_in_to_bilibili(cx);
        } else {
            self.bili_press(Do::Follow(yes), cx);
        }
    }

    // ----- keyboard

    pub fn find_on_bilibili(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.web.page.is_some() && self.web_shown().is_some() {
            return;
        }
        let field = match self.bili.browse.screen() {
            Screen::Comic(_) => &self.bili.find,
            _ => &self.bili.search,
        };
        field.read(cx).focus(window);
        cx.notify();
    }

    /// `Some(false)` leaves the key to others, `None` to the website's keys.
    pub fn bili_key(
        &mut self,
        combo: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        let Some(page) = self.web_shown() else {
            match combo {
                "alt+left" | "backspace" if self.bili.browse.can_go_back() => {
                    if combo == "backspace" && !self.focus_handle.is_focused(window) {
                        return Some(false);
                    }
                    self.bili_back(cx);
                }
                "ctrl+r" | "f5" => self.bili_again(cx),
                _ => return Some(false),
            }
            return Some(true);
        };
        if page.chapter().is_none() {
            return Some(combo != "f11");
        }
        match combo {
            "left" => self.turn_chapter(-1, true, cx),
            "right" => self.turn_chapter(1, true, cx),
            "space" | "pagedown" => self.turn_chapter(1, false, cx),
            "pageup" => self.turn_chapter(-1, false, cx),
            "home" => self.tell_chapter(&Do::Go(1, 0.0)),
            "end" => self.tell_chapter(&Do::Go(9999, 0.0)),
            "alt+left" => self.close_chapter(cx),
            "ctrl+r" | "f5" => self.reload_chapter(cx),
            "ctrl+l" | "alt+d" | "ctrl+d" | "alt+right" => {}
            _ => return None,
        }
        Some(true)
    }

    /// Whether Escape had something to do here.
    pub fn bili_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.web.section != Section::Bilibili {
            return false;
        }
        let shown = self.web_shown().map(|p| p.chapter().is_some());
        match shown {
            Some(false) => self.cancel_sign_in(cx),
            Some(true) => {
                let page = self.web.page.as_mut().and_then(OpenPage::chapter_mut);
                if page.is_some_and(|c| c.panel.take().is_some()) || self.leave_panel() {
                } else if self.web.full {
                    self.toggle_web_full_screen(window, cx);
                } else {
                    self.close_chapter(cx);
                }
            }
            None if self.bili.panel.take().is_some() => {}
            None if !self.focus_handle.is_focused(window) => self.focus_handle.focus(window),
            None if self.bili.browse.can_go_back() => self.bili_back(cx),
            None => {}
        }
        true
    }

    // ----- words in titles and descriptions

    pub fn bili_text_shown(&self) -> bool {
        self.route == Route::Comics
            && self.web.section == Section::Bilibili
            && self.comic.is_none()
            && self
                .web
                .page
                .as_ref()
                .is_none_or(|p| matches!(p.kind, Kind::Site))
            && self.bili.browse.comic().is_some()
    }

    pub fn bili_source(&self) -> Option<PopupSource> {
        if !self.bili_text_shown() {
            return None;
        }
        let card = &self.bili.browse.comic()?.card;
        Some(PopupSource {
            id: "web:manga.bilibili.com".to_owned(),
            title: card.title.clone(),
            lang: Lang::Zh,
        })
    }

    pub fn bili_text(&self, n: usize) -> Option<String> {
        self.bili.texts.get(n).map(|b| b.text.clone())
    }

    /// `false` when no text is there.
    pub fn bili_lookup(&mut self, at: Point<Pixels>, now: bool, cx: &mut Context<Self>) -> bool {
        if !self.bili_text_shown() {
            return false;
        }
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let Some((n, byte)) = bubbles::at(self.bili.texts.iter(), x, y, 0.0) else {
            return false;
        };
        self.note_pointer_on_text(at);
        let bubble = self.bili.texts[n].clone();
        let text = bubble.text.clone();
        let area = Bounds::new(Point::default(), size(px(9999.0), px(9999.0)));
        let anchor = LookupAnchor::boxes(Arc::new(bubble), Point::default(), 1.0, area);
        let place = Bounds::new(at, size(px(1.0), px(1.0)));
        if now {
            self.trigger_reader_hover_lookup(0, n, 0, byte, &text, place, Some(anchor), cx);
        } else {
            self.schedule_or_trigger_reader_hover_lookup(
                0,
                n,
                0,
                byte,
                &text,
                place,
                Some(anchor),
                cx,
            );
        }
        true
    }

    // ----- covers

    pub fn next_bili_frame(&mut self) {
        let tab = &mut self.bili;
        tab.frame += 1;
        tab.texts.clear();
        if tab.covers.len() <= COVERS {
            return;
        }
        let mut used: Vec<u64> = tab.covers.values().map(|c| c.used).collect();
        used.sort_unstable_by(|a, b| b.cmp(a));
        let least = used[COVERS * 3 / 4].min(tab.frame.saturating_sub(3));
        let old: HashSet<String> = tab
            .covers
            .iter()
            .filter(|(_, c)| c.used <= least && !c.fetching)
            .map(|(url, _)| url.clone())
            .collect();
        for url in old {
            let cover = tab.covers.remove(&url);
            self.comic_retired.extend(cover.and_then(|c| c.image));
        }
    }

    /// A cover for a place `width` screen pixels wide, as soon as it is there.
    pub fn bili_cover(
        &mut self,
        url: &str,
        width: u32,
        shape: f32,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        if url.is_empty() {
            return None;
        }
        let tab = &mut self.bili;
        let frame = tab.frame;
        let free = tab.fetching < FETCHES;
        let cover = tab.covers.entry(url.to_owned()).or_insert(Cover {
            image: None,
            width: 0,
            shape,
            used: frame,
            fetching: false,
            failed: false,
        });
        cover.used = frame;
        let shown = cover.image.clone();
        let good = cover.width * 10 >= width * 9 && (cover.shape / shape - 1.0).abs() < 0.01;
        if good || cover.fetching || cover.failed || !free {
            return shown;
        }
        cover.fetching = true;
        (cover.width, cover.shape) = (width, shape);
        tab.fetching += 1;
        let url = url.to_owned();
        cx.spawn(async move |this, cx| {
            let at = url.clone();
            let image = cx
                .background_executor()
                .spawn(async move { read_cover(&at, width, shape) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.bili.fetching -= 1;
                // The next one waits for a place.
                cx.notify();
                let Some(cover) = app.bili.covers.get_mut(&url) else {
                    return;
                };
                cover.fetching = false;
                cover.failed = image.is_none();
                if image.is_some() {
                    let old = std::mem::replace(&mut cover.image, image);
                    app.comic_retired.extend(old);
                }
            });
        })
        .detach();
        if frame % 500 == 1 {
            cx.background_executor()
                .spawn(async { trim_disk() })
                .detach();
        }
        shown
    }
}
