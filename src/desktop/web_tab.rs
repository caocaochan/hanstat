//! "Read on the web" in the Comics tab: the start page, the open website, and
//! the words in its pictures (docs/comics-plan.md §7). Drawing is in
//! `views/web.rs`, the browser in `web_view.rs`.

use crate::app::{Route, YeduApp};
use crate::comic_reader::{Marking, PageWords};
use crate::dict_popup::CardPicture;
use crate::text_input::TextInput;
use crate::views::reader::LookupAnchor;
use crate::web_view::{self, Event, Photo, Role, Taken, WebPage};
use gpui::{
    AppContext, Bounds, Context, Entity, Focusable, InputEvent as _, KeyDownEvent, MouseMoveEvent,
    Pixels, Point, Window, point, px, size,
};
use hanstat::anki::Knowledge;
use hanstat::comics::shelf;
use hanstat::ocr::{self, OcrError};
use hanstat_analysis::reader_words::ChineseCutter;
use hanstat_comics::bilibili;
use hanstat_comics::bubbles::{Bubble, Direction, korean_space_always};
use hanstat_comics::drawn::{self, Drawn};
use hanstat_comics::picture;
use hanstat_comics::reading::{PageBubble, language};
use hanstat_comics::store::WebPlace;
use hanstat_comics::text::Rect;
use hanstat_comics::web::{self, Message, Part, View, WebText};
use hanstat_reading_core::lang::Lang;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A page nobody looks at is closed after this long.
const KEPT: Duration = Duration::from_secs(5 * 60);
/// Chapter numbers of lookups: text in pictures, and the page's own text.
const PICTURES: usize = 0;
const OWN_TEXT: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WebMenu {
    Language,
    More,
}

/// The parts of the Comics tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Mine,
    Bilibili,
    Web,
}

impl Section {
    pub fn from_tag(tag: &str) -> Self {
        match tag {
            "bilibili" => Section::Bilibili,
            "web" => Section::Web,
            _ => Section::Mine,
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Section::Mine => "mine",
            Section::Bilibili => "bilibili",
            Section::Web => "web",
        }
    }
}

/// What an open page is.
pub enum Kind {
    Site,
    /// A chapter on Bilibili, in 夜读's frame.
    Chapter(Box<crate::bilibili_tab::Chapter>),
    /// Bilibili's own form.
    SignIn,
}

/// What lies above the page and takes its own clicks.
pub type Above = Rc<RefCell<Vec<(Bounds<Pixels>, f32)>>>;

/// The open website.
pub struct OpenPage {
    pub view: WebPage,
    pub kind: Kind,
    /// From the browser, never from the page.
    pub url: String,
    pub title: String,
    pub back: bool,
    pub forward: bool,
    pub loading: bool,
    /// Why there is nothing to see.
    pub failed: Option<String>,
    pub lang: Lang,
    /// Nobody has said which language it is.
    guessed: bool,
    /// Window pixels for one of the page's.
    pub scale: f32,
    /// What is visible, once it stands still.
    pub seen: Option<View>,
    pub moving: bool,
    texts: Arc<Mutex<WebText>>,
    drawn: Arc<Mutex<Drawn>>,
    /// It is being found out what the page has drawn.
    looking: bool,
    /// The panels of a chapter, and what was visible when they were found.
    frames: Option<(View, Vec<Rect>)>,
    /// Pictures looked for among what was read before.
    asked: HashSet<String>,
    pub words: PageWords,
    /// The words are not those of what is visible.
    stale: bool,
    sorting: bool,
    pub reading: bool,
    pub problem: Option<OcrError>,
    /// Text of the page itself that was looked up last, by a number.
    pub own: Vec<(usize, Bubble)>,
    cutter: Option<(usize, Arc<ChineseCutter>)>,
    /// Another page, or another language: what was begun is for nothing.
    epoch: u64,
    /// Counts movements: a picture taken during one is worth nothing.
    moves: u64,
    pointer: Option<Point<Pixels>>,
    /// Where GPUI was last told the pointer went onto the page.
    told: Option<Point<Pixels>>,
    arrived: Option<Point<Pixels>>,
    /// The keyboard belongs to the page.
    focused: bool,
    /// What is being loaded.
    going: String,
    /// The page before one that could not be opened.
    before: Option<String>,
    scroll_to: Option<f64>,
}

pub struct WebTab {
    /// The part of the Comics tab that is chosen.
    pub section: Section,
    pub address: Entity<TextInput>,
    pub bookmarks: Vec<WebPlace>,
    pub visited: Vec<WebPlace>,
    pub menu: Option<WebMenu>,
    pub page: Option<OpenPage>,
    /// The browser starts, to open this.
    pub opening: Option<(String, Kind)>,
    pub problem: Option<String>,
    /// *Clear all* was clicked once.
    pub sure: bool,
    pub full: bool,
    pub area: Bounds<Pixels>,
    pub above: Above,
    /// Holes from the most recent full `YeduApp::render`.
    pub app_above: Vec<(Bounds<Pixels>, f32)>,
    /// Holes from `MascotOverlayView` (figure and speech bubble), replaced on
    /// every mascot paint so independent mascot repaints never accumulate.
    pub mascot_above: Above,
    /// Last applied mascot holes so we only re-place the web view when they change.
    pub applied_mascot_above: Vec<(Bounds<Pixels>, f32)>,
    /// The same, once everything is drawn.
    covered: Vec<Bounds<Pixels>>,
    taken: Taken,
    /// What to open again, and how far down it was.
    left: Option<(String, f64)>,
    visits: u64,
    /// Which page the events of a browser are about.
    serial: u64,
}

impl WebTab {
    pub fn new(section: Section, cx: &mut Context<YeduApp>) -> Self {
        let app = cx.entity().downgrade();
        let leaving = app.clone();
        let address = cx.new(|cx| {
            TextInput::new("Search or enter an address", None, cx)
                .on_submit(move |typed, window, cx| {
                    let (app, typed) = (app.clone(), typed.to_owned());
                    window.defer(cx, move |window, cx| {
                        let _ = app.update(cx, |app, cx| {
                            if let Some(url) = web::address(&typed) {
                                app.open_web(url, window, cx);
                            }
                        });
                    });
                })
                .on_cancel(move |window, cx| {
                    let app = leaving.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = app.update(cx, |app, cx| app.show_address(window, cx));
                    });
                })
        });
        Self {
            section,
            address,
            bookmarks: Vec::new(),
            visited: Vec::new(),
            menu: None,
            page: None,
            opening: None,
            problem: None,
            sure: false,
            full: false,
            area: Bounds::default(),
            above: Above::default(),
            app_above: Vec::new(),
            mascot_above: Above::default(),
            applied_mascot_above: Vec::new(),
            covered: Vec::new(),
            taken: Taken::default(),
            left: None,
            visits: 0,
            serial: 0,
        }
    }

    pub fn is_bookmarked(&self) -> bool {
        self.page
            .as_ref()
            .is_some_and(|p| self.bookmarks.iter().any(|b| b.url == p.url))
    }
}

pub fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn direction(lang: Lang) -> Direction {
    if lang == Lang::Ja {
        Direction::RightToLeft
    } else {
        Direction::LeftToRight
    }
}

fn read_by(engine: ocr::Engine, lang: Lang) -> String {
    format!("{}|{}", engine.id(lang), lang.tag())
}

/// Cookies and the like; apart from JJWXC's.
pub fn profile() -> PathBuf {
    hanstat::models::app_dir().join("web")
}

impl OpenPage {
    fn new(view: WebPage, kind: Kind, url: String, lang: Lang, scroll_to: Option<f64>) -> Self {
        Self {
            view,
            guessed: matches!(kind, Kind::Site),
            kind,
            url,
            title: String::new(),
            back: false,
            forward: false,
            loading: true,
            failed: None,
            lang,
            scale: 1.0,
            seen: None,
            moving: false,
            texts: Arc::default(),
            drawn: Arc::default(),
            looking: false,
            frames: None,
            asked: HashSet::new(),
            words: PageWords::default(),
            stale: false,
            sorting: false,
            reading: false,
            problem: None,
            own: Vec::new(),
            cutter: None,
            epoch: 0,
            moves: 0,
            pointer: None,
            told: None,
            arrived: None,
            focused: false,
            going: String::new(),
            before: None,
            scroll_to,
        }
    }

    /// Another number after every movement.
    pub fn moved(&self) -> u64 {
        self.moves
    }

    pub fn chapter(&self) -> Option<&crate::bilibili_tab::Chapter> {
        match &self.kind {
            Kind::Chapter(c) => Some(c),
            _ => None,
        }
    }

    pub fn chapter_mut(&mut self) -> Option<&mut crate::bilibili_tab::Chapter> {
        match &mut self.kind {
            Kind::Chapter(c) => Some(c),
            _ => None,
        }
    }

    /// Nothing of the last page is there any more.
    fn forget(&mut self) {
        self.seen = None;
        self.moving = false;
        self.words = PageWords::default();
        self.own.clear();
        self.pointer = None;
        self.stale = false;
        self.moves += 1;
        self.epoch += 1;
        self.reading = false;
        self.looking = false;
    }

    fn read_again(&mut self) {
        locked(&self.texts).clear();
        self.asked.clear();
        self.words = PageWords::default();
        self.problem = None;
        self.reading = false;
        self.looking = false;
        self.epoch += 1;
    }

    /// The panels on the screen, once they are known.
    pub fn frames(&self) -> Option<&[Rect]> {
        let (on, found) = self.frames.as_ref()?;
        (Some(on) == self.seen.as_ref()).then_some(found.as_slice())
    }

    /// How much larger a panel may get.
    pub fn sharp_until(&self) -> f32 {
        locked(&self.drawn).sharp_until()
    }

    pub fn on_page(&self, area: Bounds<Pixels>, at: Point<Pixels>) -> (f32, f32) {
        let at = at - area.origin;
        (f32::from(at.x) / self.scale, f32::from(at.y) / self.scale)
    }

    /// The panel a bubble is in, for a card. The site's own text has none.
    pub fn card_picture(&self, chapter: usize, number: usize) -> Option<CardPicture> {
        if chapter == OWN_TEXT || self.moving {
            return None;
        }
        let text = self.words.bubbles.get(number)?.bubble.rect;
        let told = locked(&self.drawn).told_last().clone();
        let taken = self.view.capture();
        Some(CardPicture::new(move || {
            let photo = taken.recv_blocking().map_err(|e| e.to_string())??;
            hanstat_comics::card::of_view(&photo.decode()?, &told, &text)
        }))
    }

    pub fn bubble(&self, chapter: usize, number: usize) -> Option<&Bubble> {
        if chapter == OWN_TEXT {
            return self.own.iter().find(|o| o.0 == number).map(|o| &o.1);
        }
        self.words.bubbles.get(number).map(|b| &b.bubble)
    }
}

/// Narrower pictures, in pixels of the screen, are read enlarged.
const NARROW: u32 = 600;

/// What is needed to read a captured page.
struct Reading {
    view: View,
    parts: Vec<Part>,
    engine: ocr::Engine,
    lang: Lang,
    texts: Arc<Mutex<WebText>>,
    /// When the page draws something itself.
    drawn: Option<Arc<Mutex<Drawn>>>,
    site: String,
}

impl Reading {
    /// `photo` is the visible page. The browser can also give parts of it larger
    /// than they are, but resizes the page for each, which flickers.
    fn run(self, photo: &Photo) -> Result<(), OcrError> {
        let failed = OcrError::Failed;
        let whole = photo.decode().map_err(failed)?;
        if let Some(drawn) = &self.drawn {
            locked(drawn).look(&whole, whole.width(), whole.height());
        }
        let by = whole.width() as f32 / self.view.width;
        for part in self.parts {
            let on = |v: f32| (v * by).round().max(0.0) as u32;
            let (x, y) = (on(part.rect.x0), on(part.rect.y0));
            let (w, h) = (on(part.rect.x1), on(part.rect.y1));
            let (w, h) = (w.min(whole.width()), h.min(whole.height()));
            if w <= x || h <= y {
                continue;
            }
            let mut image = image::imageops::crop_imm(&whole, x, y, w - x, h - y).to_image();
            // Small text is found more often when it is larger.
            if image.width() < NARROW {
                let (w, h) = (image.width() * 3 / 2, image.height() * 3 / 2);
                let smooth = image::imageops::FilterType::CatmullRom;
                image = image::imageops::resize(&image, w, h, smooth);
            }
            let (w, h) = image.dimensions();
            let page = ocr::Page::new(w, h, picture::rgb(&image)).map_err(failed)?;
            let lines = ocr::read(self.engine, Arc::new(page), self.lang)?;
            let lines = web::lines_on_page(lines, &part, w);
            locked(&self.texts).merge(&self.view, &part, lines);
        }
        if let Ok(cache) = shelf().texts() {
            let read_by = read_by(self.engine, self.lang);
            for p in self
                .view
                .pictures
                .iter()
                .filter(|p| WebText::lasts(&p.name))
            {
                let text = locked(&self.texts).get(&p.name).cloned();
                if let Some(text) = text {
                    cache.keep_web_text(&self.site, &p.name, &read_by, &text);
                }
            }
        }
        Ok(())
    }
}

impl YeduApp {
    /// The website on the screen.
    pub fn web_shown(&self) -> Option<&OpenPage> {
        let on = self.route == Route::Comics && self.comic.is_none();
        let page = self.web.page.as_ref().filter(|_| on)?;
        let part = match page.kind {
            Kind::Site => Section::Web,
            _ => Section::Bilibili,
        };
        (self.web.section == part).then_some(page)
    }

    /// Text comes from pictures, a comic's or a website's, or from a card: there
    /// is no book.
    pub fn no_book_shown(&self) -> bool {
        self.comic_shown().is_some()
            || self.web_shown().is_some()
            || self.bili_text_shown()
            || self.card_text_shown()
    }

    /// *My comics*, *Bilibili* or *Web*.
    pub fn choose_section(
        &mut self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_all_popups();
        if self.web.section != section {
            self.leave_web(cx);
        }
        self.web.section = section;
        self.web.menu = None;
        self.comics.menu = None;
        self.store.settings.comics_section = section.tag().to_owned();
        let _ = self.store.settings.save();
        self.focus_handle.focus(window);
        self.enter_web(cx);
        cx.notify();
    }

    /// The page goes out of sight, and after a while away.
    pub fn leave_web(&mut self, cx: &mut Context<Self>) {
        self.web.visits += 1;
        self.web.menu = None;
        self.web.full = false;
        self.leave_bilibili(cx);
        let visit = self.web.visits;
        let Some(page) = &self.web.page else {
            return;
        };
        page.view.show(false);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(KEPT).await;
            let answer = this.update(cx, |app, _| {
                let page = app.web.page.as_ref();
                page.filter(|_| app.web.visits == visit)
                    .map(|p| (p.url.clone(), p.view.scrolled()))
            });
            let Ok(Some((url, answer))) = answer else {
                return;
            };
            let scrolled = answer.recv().await.unwrap_or(0.0);
            let _ = this.update(cx, |app, _| {
                if app.web.visits == visit {
                    let page = app.web.page.take();
                    // A chapter's place is in the reading history.
                    if page.is_some_and(|p| matches!(p.kind, Kind::Site)) {
                        app.web.left = Some((url, scrolled));
                    }
                }
            });
        })
        .detach();
    }

    /// Back in the Comics tab.
    pub fn enter_web(&mut self, cx: &mut Context<Self>) {
        self.web.visits += 1;
        match self.web.section {
            Section::Web => self.reload_web_places(cx),
            Section::Bilibili => self.enter_bilibili(cx),
            Section::Mine => {}
        }
    }

    pub fn reload_web_places(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let list = cx.background_executor().spawn(async {
                let shelf = shelf();
                if !shelf.has_store() {
                    return Ok(Default::default());
                }
                let store = shelf.store()?;
                Ok::<_, String>((store.bookmarks()?, store.visited()?))
            });
            let list = list.await;
            let _ = this.update(cx, |app, cx| {
                if let Ok((bookmarks, visited)) = list {
                    app.web.bookmarks = bookmarks;
                    app.web.visited = visited;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Changes the store in the background and reads the lists again.
    pub fn change_web_store(
        &self,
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
                app.reload_web_places(cx);
            });
        })
        .detach();
    }

    pub fn open_web(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        if !web::allowed(&url) {
            return;
        }
        self.web.section = Section::Web;
        self.open_page(url, Kind::Site, window, cx);
    }

    /// Opens a page in place of the one that is open.
    pub fn open_page(
        &mut self,
        url: String,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_all_popups();
        self.web.menu = None;
        self.web.problem = None;
        self.focus_handle.focus(window);
        // One made for another kind of page has another script.
        let same = |p: &OpenPage| std::mem::discriminant(&p.kind) == std::mem::discriminant(&kind);
        if self.web.page.as_ref().is_some_and(|p| !same(p))
            && let Some(old) = self.web.page.take()
            && matches!(old.kind, Kind::Site)
        {
            self.web.left = Some((old.url, 0.0));
        }
        if let Some(page) = &mut self.web.page {
            page.kind = kind;
            page.failed = None;
            page.loading = true;
            page.view.load(&url);
            self.web.address.update(cx, |a, _| a.set_value(url));
            cx.notify();
            return;
        }
        let part = match &kind {
            Kind::Site => bilibili::Role::Site,
            _ => bilibili::Role::Shown,
        };
        let role = Role::Shown(bilibili::script(part, Some(&self.bili_theme())));
        let starting = self.web.opening.replace((url, kind)).is_some();
        cx.notify();
        if starting {
            return;
        }
        let Some(parent) = web_view::main_window(window) else {
            return;
        };
        let taken = Rc::clone(&self.web.taken);
        let (out, news) = async_channel::unbounded();
        cx.spawn_in(window, async move |this, cx| {
            // The browser pumps messages while it starts, and those need the
            // app: nothing of it is borrowed here.
            let view = WebPage::new(parent, profile(), taken, role, out);
            let ready = this.update_in(cx, |app, window, cx| {
                let (url, kind) = app.web.opening.take()?;
                match view {
                    Ok(view) => {
                        let last = app.store.settings.comics_reader.lang.as_deref();
                        let lang = last.and_then(Lang::from_code).unwrap_or(Lang::Zh);
                        let site = matches!(kind, Kind::Site);
                        let lang = if site { lang } else { Lang::Zh };
                        let left = app.web.left.take_if(|_| site).filter(|l| l.0 == url);
                        view.load(&url);
                        let left = left.map(|l| l.1);
                        app.web.page = Some(OpenPage::new(view, kind, url, lang, left));
                        app.web.serial += 1;
                        app.show_address(window, cx);
                        cx.notify();
                        Some(app.web.serial)
                    }
                    Err(e) => {
                        app.web.problem = Some(e);
                        cx.notify();
                        None
                    }
                }
            });
            let Ok(Some(serial)) = ready else { return };
            while let Ok(event) = news.recv().await {
                let told = this.update_in(cx, |app, window, cx| {
                    if app.web.serial != serial {
                        return None;
                    }
                    app.web_event(event, window, cx);
                    let page = app.web.page.as_mut();
                    page.and_then(|p| p.arrived.take()).map(|position| {
                        MouseMoveEvent {
                            position,
                            pressed_button: None,
                            modifiers: window.modifiers(),
                        }
                        .to_platform_input()
                    })
                });
                let Ok(arrived) = told else { return };
                // The app is free again: this reaches everything under it.
                if let Some(event) = arrived {
                    let _ = cx.update(|window, cx| {
                        window.dispatch_event(event, cx);
                    });
                }
            }
        })
        .detach();
    }

    /// The page that was closed while it was out of sight, or a visit is left.
    pub fn web_left_at(&self) -> Option<&str> {
        self.web.left.as_ref().map(|l| l.0.as_str())
    }

    /// Closes the website for the start page.
    pub fn close_web(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_all_popups();
        self.web.page = None;
        self.web.left = None;
        self.web.menu = None;
        self.web.full = false;
        self.web.address.update(cx, |a, _| a.set_value(""));
        self.focus_handle.focus(window);
        self.reload_web_places(cx);
        cx.notify();
    }

    /// The address field says again where the page is.
    fn show_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.web.page.as_ref().map(|p| p.url.clone());
        self.web
            .address
            .update(cx, |a, _| a.set_value(url.unwrap_or_default()));
        self.focus_handle.focus(window);
        cx.notify();
    }

    pub fn edit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_all_popups();
        self.web.address.update(cx, |a, cx| {
            a.focus(window);
            a.select_everything();
            cx.notify();
        });
        cx.notify();
    }

    fn web_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let editing = {
            let address = self.web.address.read(cx);
            address.focus_handle(cx).is_focused(window)
        };
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        match event {
            Event::Message(json) => {
                let ours = page.chapter().is_some();
                if let Some(m) = web::message(&json) {
                    self.web_message(m, window, cx);
                } else if let Some(said) = bilibili::message(&json).filter(|_| ours) {
                    self.chapter_said(said, cx);
                }
                return;
            }
            Event::Leaving(url) => {
                page.going = url;
                page.before = None;
                page.loading = true;
                page.failed = None;
                page.forget();
                self.close_all_popups();
            }
            Event::Here { url, back, forward } => {
                (page.back, page.forward) = (back, forward);
                if url == "about:blank" || page.url == url {
                    cx.notify();
                    return;
                }
                page.url = url;
                if matches!(page.kind, Kind::SignIn) && bilibili::is_signed_in_at(&page.url) {
                    self.bili_signed_in(window, cx);
                    return;
                }
                self.web_language_known(cx);
                if !editing {
                    let url = self.web.page.as_ref().map(|p| p.url.clone());
                    self.web
                        .address
                        .update(cx, |a, _| a.set_value(url.unwrap_or_default()));
                }
            }
            Event::Title(title) => {
                page.title = title.chars().take(300).collect();
                self.remember_visit(cx);
            }
            Event::Loaded(result) => {
                page.loading = false;
                // A new page does not always take over the keyboard.
                if page.focused && window.is_window_active() {
                    page.view.focus();
                }
                page.failed = result.err();
                if page.failed.is_some() {
                    // The browser itself is still on the last page.
                    if page.url != page.going && web::allowed(&page.going) {
                        let going = page.going.clone();
                        page.before = Some(std::mem::replace(&mut page.url, going));
                        self.show_address(window, cx);
                    }
                } else {
                    if let Some(y) = page.scroll_to.take() {
                        page.view.run(&format!("window.scrollTo(0,{y})"));
                    }
                    page.view.run("window.__yedu&&__yedu.again()");
                    // The colours may be others than when the browser started.
                    if matches!(page.kind, Kind::Site) && page.url.starts_with(bilibili::HOME) {
                        let theme = self.bili_theme();
                        if let Some(page) = &self.web.page {
                            page.view.run(&bilibili::Do::Theme(theme).script());
                        }
                    }
                    self.remember_visit(cx);
                }
            }
            Event::NewWindow(_) if page.chapter().is_some() => {}
            Event::NewWindow(url) => {
                // Back returns to the page the link was on.
                if web::allowed(&url) {
                    page.view.load(&url);
                }
            }
            Event::Blocked => self.push_toast(
                "This link does not lead to a website, so 夜读 did not open it",
                cx,
            ),
            Event::Download => {
                self.push_toast("夜读 does not download files from websites", cx);
            }
            #[cfg(target_os = "linux")]
            Event::Drawn => {}
            #[cfg(target_os = "linux")]
            Event::Copied(text) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                return;
            }
            #[cfg(not(target_os = "linux"))]
            Event::Key(keystroke) => {
                let ev = KeyDownEvent {
                    keystroke,
                    is_held: false,
                };
                self.handle_key_down(&ev, window, cx);
            }
            Event::Crashed => {
                page.forget();
                page.loading = false;
                page.failed = Some("The browser stopped working on this page.".to_owned());
                self.close_all_popups();
            }
        }
        cx.notify();
    }

    fn remember_visit(&mut self, cx: &mut Context<Self>) {
        let page = self.web.page.as_ref().filter(|p| p.failed.is_none());
        let Some(page) = page.filter(|p| matches!(p.kind, Kind::Site)) else {
            return;
        };
        let (url, title) = (page.url.clone(), page.title.clone());
        self.change_web_store(move |s| s.visit(&url, &title), cx);
    }

    fn web_message(&mut self, m: Message, window: &mut Window, cx: &mut Context<Self>) {
        let area = self.web.area;
        let screen = window.scale_factor();
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        match m {
            Message::Moved(scrolled) => {
                page.moving = true;
                page.moves += 1;
                if scrolled {
                    self.close_all_popups();
                }
                cx.notify();
            }
            Message::View(view) => {
                page.moving = false;
                // Elsewhere the page is told a rounded density.
                page.scale = if cfg!(windows) {
                    view.density / screen
                } else {
                    f32::from(area.size.width) / view.width
                };
                let view = locked(&page.drawn).told(&view);
                page.stale |= page.seen.as_ref() != Some(&view);
                page.seen = Some(view);
                cx.notify();
            }
            Message::Left => page.pointer = None,
            Message::Down => {
                self.focus_handle.focus(window);
                self.web.menu = None;
                self.lookup_key_close.on_other_input();
                if self.close_all_popups() {
                    self.popup_dismissed_at = Instant::now();
                }
                cx.notify();
            }
            Message::Point { x, y, keys } => {
                // The page under a popup is told of the pointer as well, or
                // was told just before.
                let mouse = window.mouse_position();
                if !cfg!(windows) && self.web.covered.iter().any(|b| b.contains(&mouse)) {
                    return;
                }
                let at = point(
                    area.origin.x + px(x * page.scale),
                    area.origin.y + px(y * page.scale),
                );
                page.pointer = Some(at);
                if let Some(chapter) = page.chapter_mut() {
                    let below = area.bottom() - at.y;
                    let edge = (at.y - area.top()).min(below) < px(56.0);
                    if std::mem::replace(&mut chapter.bars, edge) != edge {
                        cx.notify();
                    }
                }
                // Windows tells GPUI nothing once the pointer is over the
                // page: a button would stay lit, with its tooltip.
                let off = (at - mouse).magnitude() > 2.0;
                if off && page.told != Some(mouse) {
                    page.told = Some(at);
                    page.arrived = Some(at);
                }
                let held = gpui::Modifiers {
                    control: keys.control,
                    alt: keys.alt,
                    shift: keys.shift,
                    platform: keys.meta,
                    ..Default::default()
                };
                // The popup is not told when the pointer goes from it to the
                // page's window.
                for level in 0..3 {
                    self.set_popup_hovered(level, false, cx);
                }
                if self.popup_resize_drag.is_none()
                    && !self.popup_lookup_off()
                    && self.dict_engine.modifier.is_held(&held)
                {
                    self.web_lookup(at, false, cx);
                } else if self.web_text_at(at).is_some() {
                    self.note_pointer_on_text(at);
                }
                self.reader_pointer_moved(at, cx);
            }
            Message::Keys(keys) => {
                let ev = gpui::ModifiersChangedEvent {
                    modifiers: gpui::Modifiers {
                        control: keys.control,
                        alt: keys.alt,
                        shift: keys.shift,
                        platform: keys.meta,
                        ..Default::default()
                    },
                    capslock: Default::default(),
                };
                self.handle_modifiers_changed(&ev, window, cx);
            }
            Message::Text(bubble, byte) => {
                let known = page.own.iter().find(|o| o.1 == bubble).map(|o| o.0);
                let number = known.unwrap_or_else(|| {
                    let next = page.own.last().map_or(0, |o| o.0 + 1);
                    page.own.push((next, bubble));
                    if page.own.len() > 6 {
                        page.own.remove(0);
                    }
                    next
                });
                if let Some(at) = page.pointer {
                    self.web_look_up(OWN_TEXT, number, byte, at, false, cx);
                }
            }
        }
    }

    // ----- words

    pub(super) fn web_text_at(&self, at: Point<Pixels>) -> Option<(usize, usize)> {
        let page = self.web_shown().filter(|p| !p.moving)?;
        let (x, y) = page.on_page(self.web.area, at);
        let bubbles = page.words.bubbles.iter().map(|b| &b.bubble);
        hanstat_comics::bubbles::at(bubbles, x, y, 0.0)
    }

    pub fn web_lookup(&mut self, at: Point<Pixels>, now: bool, cx: &mut Context<Self>) {
        if let Some((number, byte)) = self.web_text_at(at) {
            self.web_look_up(PICTURES, number, byte, at, now, cx);
        } else if let Some(page) = self.web_shown().filter(|p| !p.moving) {
            // The answer comes as a message.
            let (x, y) = page.on_page(self.web.area, at);
            page.view
                .run(&format!("window.__yedu&&__yedu.text({x},{y})"));
        }
    }

    /// Where the pointer is on the page, when a lookup key is pressed.
    pub fn web_lookup_here(&mut self, cx: &mut Context<Self>) -> bool {
        let at = self.web_shown().and_then(|p| p.pointer);
        let over_popup = self.popup_hovered();
        let Some(at) = at.filter(|_| !over_popup) else {
            return false;
        };
        self.web_lookup(at, true, cx);
        true
    }

    fn web_look_up(
        &mut self,
        chapter: usize,
        number: usize,
        byte: usize,
        at: Point<Pixels>,
        now: bool,
        cx: &mut Context<Self>,
    ) {
        let area = self.web.area;
        let Some(page) = self.web_shown() else {
            return;
        };
        let Some(bubble) = page.bubble(chapter, number) else {
            return;
        };
        let text = bubble.text.clone();
        let anchor = LookupAnchor::boxes(Arc::new(bubble.clone()), area.origin, page.scale, area);
        self.note_pointer_on_text(at);
        let place = Bounds::new(at, size(px(1.0), px(1.0)));
        if now {
            self.trigger_reader_hover_lookup(
                chapter,
                number,
                0,
                byte,
                &text,
                place,
                Some(anchor),
                cx,
            );
        } else {
            self.schedule_or_trigger_reader_hover_lookup(
                chapter,
                number,
                0,
                byte,
                &text,
                place,
                Some(anchor),
                cx,
            );
        }
    }

    pub fn web_text(&self, chapter: usize, number: usize) -> Option<String> {
        Some(self.web_shown()?.bubble(chapter, number)?.text.clone())
    }

    pub fn web_cutter(&self) -> Option<Arc<ChineseCutter>> {
        self.web_shown()?.cutter.as_ref().map(|c| c.1.clone())
    }

    /// Does what is missing before the words on the screen are known. Called
    /// with every drawing.
    pub fn web_look(&mut self, cx: &mut Context<Self>) {
        let choice = self.store.settings.comics_ocr;
        let busy = self.active_lookup.is_some() || self.active_modal.is_some();
        if busy || self.web_shown().is_none() {
            return;
        }
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        let Some(view) = page.seen.clone().filter(|_| !page.moving) else {
            return;
        };
        if page.looking {
            return;
        }
        if !page.reading && locked(&page.drawn).asks() {
            page.looking = true;
            let (epoch, moves) = (page.epoch, page.moves);
            let (drawn, taken) = (Arc::clone(&page.drawn), page.view.capture());
            cx.spawn(async move |this, cx| {
                let task = cx.background_executor().spawn(async move {
                    let image = taken.recv().await.ok()?.ok()?.decode().ok()?;
                    Some((image, drawn))
                });
                let taken = task.await;
                let _ = this.update(cx, |app, cx| {
                    let Some(page) = app.web.page.as_mut().filter(|p| p.epoch == epoch) else {
                        return;
                    };
                    page.looking = false;
                    cx.notify();
                    if page.moving || page.moves != moves {
                        return;
                    }
                    let now = match taken {
                        Some((i, drawn)) => locked(&drawn).look(&i, i.width(), i.height()),
                        // As if nothing was there.
                        None => locked(&page.drawn).look(&[], 0, 0),
                    };
                    page.stale |= page.seen.as_ref() != Some(&now);
                    page.seen = Some(now);
                });
            })
            .detach();
            return;
        }
        if page.stale && !page.sorting {
            self.web_sort(view, cx);
            return;
        }
        let blocked = !matches!(page.problem, None | Some(OcrError::Failed(_)));
        if page.reading || page.sorting || blocked {
            return;
        }
        let (lang, epoch, moves) = (page.lang, page.epoch, page.moves);
        let engine = ocr::engine_for(choice, lang);
        let site = web::site(&page.url).unwrap_or_default();
        let texts = Arc::clone(&page.texts);
        let new: Vec<String> = view
            .pictures
            .iter()
            .map(|p| p.name.clone())
            .filter(|n| WebText::lasts(n) && !page.asked.contains(n))
            .collect();
        if !new.is_empty() {
            page.asked.extend(new.iter().cloned());
            page.reading = true;
            cx.spawn(async move |this, cx| {
                let task = cx.background_executor().spawn(async move {
                    let Ok(cache) = shelf().texts() else { return };
                    let read_by = read_by(engine, lang);
                    for name in new {
                        if let Some(text) = cache.web_text(&site, &name, &read_by) {
                            locked(&texts).put(&name, text);
                        }
                    }
                });
                task.await;
                let _ = this.update(cx, |app, cx| app.web_read(epoch, Ok(()), cx));
            })
            .detach();
            return;
        }
        let parts = locked(&page.texts).parts(&view);
        if parts.is_empty() {
            self.find_panels(view, cx);
            return;
        }
        if !ocr::missing(engine, lang).is_empty() {
            page.problem = Some(OcrError::NotInstalled);
            self.comic_waits = true;
            cx.notify();
            return;
        }
        page.reading = true;
        let drawn = Some(Arc::clone(&page.drawn)).filter(|d| locked(d).any());
        let whole = page.view.capture();
        let reading = Reading {
            view,
            parts,
            engine,
            lang,
            texts,
            drawn,
            site,
        };
        cx.spawn(async move |this, cx| {
            let taken = whole.recv().await;
            let taken = taken.unwrap_or_else(|_| Err("the browser is gone".to_owned()));
            let still = this.update(cx, |app, cx| {
                let page = app.web.page.as_mut();
                let still = page
                    .as_ref()
                    .is_some_and(|p| p.epoch == epoch && p.moves == moves && !p.moving);
                if !still && let Some(p) = page.filter(|p| p.epoch == epoch) {
                    p.reading = false;
                    cx.notify();
                }
                still
            });
            if !matches!(still, Ok(true)) {
                return;
            }
            let read = match taken {
                Ok(photo) => {
                    let task = async move { reading.run(&photo) };
                    cx.background_executor().spawn(task).await
                }
                Err(e) => Err(OcrError::Failed(e)),
            };
            let _ = this.update(cx, |app, cx| app.web_read(epoch, read, cx));
        })
        .detach();
        cx.notify();
    }

    /// For a click on one; only in a chapter that is shown whole.
    fn find_panels(&mut self, view: View, cx: &mut Context<Self>) {
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        if page.chapter().is_none() || view.is_zoomed() || page.frames().is_some() {
            return;
        }
        page.looking = true;
        let (epoch, moves, taken) = (page.epoch, page.moves, page.view.capture());
        let told = locked(&page.drawn).told_last().clone();
        cx.spawn(async move |this, cx| {
            let task = cx.background_executor().spawn(async move {
                let image = taken.recv().await.ok()?.ok()?.decode().ok()?;
                let (w, h) = image.dimensions();
                Some(drawn::frames(&told, w, h, &image))
            });
            let found = task.await.unwrap_or_default();
            let _ = this.update(cx, |app, cx| {
                let Some(page) = app.web.page.as_mut().filter(|p| p.epoch == epoch) else {
                    return;
                };
                page.looking = false;
                if !page.moving && page.moves == moves {
                    page.frames = Some((view, found));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn web_read(&mut self, epoch: u64, read: Result<(), OcrError>, cx: &mut Context<Self>) {
        let Some(page) = self.web.page.as_mut().filter(|p| p.epoch == epoch) else {
            return;
        };
        page.reading = false;
        page.stale = true;
        if let Err(e) = &read {
            // Once more when something moves, not at once and for ever.
            if let Some(view) = &page.seen {
                locked(&page.texts).give_up(view);
            }
            self.comic_waits |= *e == OcrError::NotInstalled;
        }
        page.problem = read.err();
        cx.notify();
    }

    /// Makes bubbles of the lines that are visible now.
    fn web_sort(&mut self, view: View, cx: &mut Context<Self>) {
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        page.stale = false;
        page.sorting = true;
        let (lang, texts, epoch) = (page.lang, Arc::clone(&page.texts), page.epoch);
        let shown = view.clone();
        cx.spawn(async move |this, cx| {
            let task = cx.background_executor().spawn(async move {
                let kiwi = lang
                    .is_ko()
                    .then(hanstat::korean::Analyzer::shared_any)
                    .flatten();
                let space = |a: &str, b: &str| match kiwi.as_deref() {
                    Some(kiwi) => ocr::korean_space(kiwi, a, b),
                    None => korean_space_always(a, b),
                };
                locked(&texts).bubbles(&view, lang, direction(lang), &space)
            });
            let found = task.await;
            let _ = this.update(cx, |app, cx| {
                let busy = app.active_lookup.is_some();
                let Some(page) = app.web.page.as_mut() else {
                    return;
                };
                page.sorting = false;
                if page.epoch != epoch {
                    return;
                }
                if busy || page.seen.as_ref() != Some(&shown) {
                    page.stale = true;
                    return;
                }
                let same = page.words.bubbles.len() == found.len()
                    && page
                        .words
                        .bubbles
                        .iter()
                        .zip(&found)
                        .all(|(a, b)| a.bubble == *b);
                if !same {
                    let bubbles = found.into_iter().map(|bubble| PageBubble {
                        bubble,
                        key: String::new(),
                        corrected: false,
                    });
                    page.words = PageWords {
                        bubbles: Arc::new(bubbles.collect()),
                        ..Default::default()
                    };
                }
                let guess = page
                    .guessed
                    .then(|| language(page.words.bubbles.iter().map(|b| b.bubble.text.as_str())));
                if let Some(lang) = guess.flatten() {
                    app.read_web_as(lang, cx);
                }
                app.mark_web_words(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn mark_web_words(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.web_shown().filter(|p| !p.words.bubbles.is_empty()) else {
            return;
        };
        let lang = page.lang;
        let key = self.mark_key(lang);
        if page.words.marked == Some(key) {
            return;
        }
        let known = self.knowledge_of(lang).cloned();
        let names = self.reader_names(lang);
        let count = names.len();
        let cutter = page.cutter.as_ref().filter(|k| k.0 == count);
        let marking = Marking {
            bubbles: Arc::clone(&page.words.bubbles),
            lang,
            known: known.unwrap_or_else(|| Arc::new(Knowledge::empty(lang.is_zh()))),
            names,
            key,
            cutter: cutter.map(|k| k.1.clone()),
            segmenter: self.store.settings.segmenter_kind(),
        };
        let bubbles = Arc::clone(&marking.bubbles);
        if let Some(page) = self.web.page.as_mut() {
            page.words.marked = Some(key);
        }
        cx.spawn(async move |this, cx| {
            let task = cx.background_executor().spawn(async move { marking.run() });
            let (marks, cutter) = task.await;
            let _ = this.update(cx, |app, cx| {
                let Some(page) = app.web.page.as_mut() else {
                    return;
                };
                if Arc::ptr_eq(&page.words.bubbles, &bubbles) && page.words.marked == Some(key) {
                    page.words.marks = marks;
                    page.cutter = cutter.map(|c| (count, c));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ----- language

    /// Asks what language the user chose for the site. Without one, each page
    /// is read as what its text looks like.
    fn web_language_known(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        page.guessed = matches!(page.kind, Kind::Site);
        let url = page.url.clone();
        cx.spawn(async move |this, cx| {
            let asked = url.clone();
            let task = cx
                .background_executor()
                .spawn(async move { shelf().store().and_then(|s| s.site_language(&asked)) });
            let Ok(Some(tag)) = task.await else { return };
            let _ = this.update(cx, |app, cx| {
                let page = app.web.page.as_ref();
                let here = page.is_some_and(|p| web::site(&p.url) == web::site(&url));
                if let Some(lang) = Lang::from_code(&tag).filter(|_| here) {
                    app.read_web_as(lang, cx);
                }
            });
        })
        .detach();
    }

    /// The user's choice, which stays with the site.
    pub fn set_web_lang(&mut self, lang: Lang, cx: &mut Context<Self>) {
        self.web.menu = None;
        self.read_web_as(lang, cx);
        if let Some(url) = self.web.page.as_ref().map(|p| p.url.clone()) {
            self.change_web_store(move |s| s.set_site_language(&url, lang.tag()), cx);
        }
    }

    fn read_web_as(&mut self, lang: Lang, cx: &mut Context<Self>) {
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        page.guessed = false;
        if page.lang != lang {
            page.lang = lang;
            page.cutter = None;
            page.read_again();
            page.stale = true;
            self.close_all_popups();
        }
        cx.notify();
    }

    /// After a download, or another engine was chosen.
    pub fn web_engine_changed(&mut self) {
        if let Some(page) = self.web.page.as_mut() {
            page.read_again();
            page.stale = true;
        }
    }

    // ----- the bar

    pub fn toggle_web_words(&mut self, cx: &mut Context<Self>) {
        self.toggle_comic_words(cx);
        self.mark_web_words(cx);
    }

    pub fn toggle_web_menu(&mut self, menu: WebMenu, cx: &mut Context<Self>) {
        self.close_all_popups();
        self.web.sure = false;
        self.web.menu = (self.web.menu != Some(menu)).then_some(menu);
        cx.notify();
    }

    pub fn toggle_bookmark(&mut self, cx: &mut Context<Self>) {
        let on = self.web.is_bookmarked();
        let Some(page) = self.web.page.as_ref() else {
            return;
        };
        let (url, title) = (page.url.clone(), page.title.clone());
        let title = if title.trim().is_empty() {
            web::site(&url).unwrap_or_default()
        } else {
            title
        };
        self.change_web_store(move |s| s.bookmark(&url, (!on).then_some(&title)), cx);
    }

    pub fn remove_bookmark(&mut self, url: String, cx: &mut Context<Self>) {
        self.change_web_store(move |s| s.bookmark(&url, None), cx);
    }

    pub fn web_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.web.page {
            Some(p) if p.before.is_some() => {
                p.url = p.before.take().unwrap_or_default();
                p.failed = None;
                p.view.run("window.__yedu&&__yedu.again()");
                self.show_address(window, cx);
            }
            Some(p) if p.back => p.view.back(),
            Some(_) => self.close_web(window, cx),
            None => {}
        }
    }

    pub fn web_forward(&self) {
        if let Some(p) = self.web.page.as_ref().filter(|p| p.forward) {
            p.view.forward();
        }
    }

    pub fn web_reload(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        if page.loading {
            page.view.stop();
        } else if page.failed.take().is_some() {
            let url = page.url.clone();
            page.loading = true;
            page.view.load(&url);
        } else {
            page.view.reload();
        }
        cx.notify();
    }

    pub fn toggle_web_full_screen(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.web.full = !window.is_fullscreen();
        window.toggle_fullscreen();
        cx.notify();
    }

    /// Cookies, visits and recognised text: this site's, or all.
    pub fn clear_web_data(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.web.menu = None;
        self.web.sure = false;
        let site = self.web.page.as_ref().map(|p| p.url.clone());
        if !all && site.is_none() {
            return;
        }
        if all {
            self.web.left = None;
            match &self.web.page {
                Some(page) => {
                    page.view.clear_all();
                }
                None => web_view::clear_closed(&profile()),
            }
        } else if let (Some(page), Some(url)) = (&self.web.page, &site) {
            page.view.clear_site(&[&web::origin(url)]);
        }
        let which = site.filter(|_| !all);
        self.change_web_store(
            move |store| {
                store.forget_sites(which.as_deref())?;
                let site = which.as_deref().and_then(web::site);
                shelf().texts()?.forget_web(site.as_deref());
                Ok(())
            },
            cx,
        );
        if all {
            self.close_web(window, cx);
            self.push_toast("Web data cleared", cx);
        } else {
            if let Some(page) = &mut self.web.page {
                page.read_again();
                page.view.reload();
            }
            self.push_toast("Data of this site cleared", cx);
        }
    }

    // ----- keyboard

    /// The page has the keyboard, unless something of 夜读 needs it: a word
    /// that is open, a menu, the address.
    fn place_web_keyboard(&mut self, over: bool, window: &mut Window, cx: &mut Context<Self>) {
        let editing = self.web.address.read(cx).focus_handle(cx);
        let shown = self.web_shown().is_some_and(|p| p.failed.is_none());
        let theirs = shown && !over && !editing.is_focused(window);
        let Some(page) = &mut self.web.page else {
            return;
        };
        if page.focused == theirs || theirs && !window.is_window_active() {
            return;
        }
        page.focused = theirs;
        if theirs {
            page.view.focus();
            self.focus_handle.focus(window);
        } else {
            page.view.leave();
        }
    }

    /// The main window is in front again.
    pub fn web_activated(&self) {
        if let Some(page) = self.web_shown().filter(|p| p.focused) {
            page.view.focus();
        }
    }

    pub fn web_window_moved(&self) {
        if let Some(page) = &self.web.page {
            page.view.moved();
        }
    }

    /// On Linux the app has every key first, and hands on what the page gets
    /// elsewhere. `true`: 夜读 does nothing with it.
    #[cfg(target_os = "linux")]
    pub fn web_takes_key(&self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(page) = self.web_shown().filter(|p| p.focused) else {
            return false;
        };
        let Some(combo) = crate::app::format_keystroke(ev) else {
            return false;
        };
        if self.web.taken.borrow().contains(&combo.to_lowercase()) {
            return false;
        }
        // Text goes on to the input method.
        if page.view.take_key(ev, cx) {
            cx.stop_propagation();
        }
        true
    }

    /// Keys over a website or the start page. `false` leaves it to others.
    pub fn web_key(
        &mut self,
        combo: &str,
        known: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if known {
            self.toggle_popup_word_known(cx);
            return true;
        }
        if self.web.section == Section::Bilibili
            && let Some(done) = self.bili_key(&combo.to_lowercase(), window, cx)
        {
            return done;
        }
        match combo.to_lowercase().as_str() {
            "ctrl+l" | "alt+d" => self.edit_address(window, cx),
            "ctrl+d" => self.toggle_bookmark(cx),
            "ctrl+r" | "f5" => self.web_reload(cx),
            "alt+left" => self.web_back(window, cx),
            "alt+right" => self.web_forward(),
            "ctrl+u" => self.toggle_web_words(cx),
            "f11" => self.toggle_web_full_screen(window, cx),
            key => {
                let key = match key {
                    "space" => " ",
                    "pageup" => "PageUp",
                    "pagedown" => "PageDown",
                    "home" => "Home",
                    "end" => "End",
                    "left" => "ArrowLeft",
                    "right" => "ArrowRight",
                    "up" => "ArrowUp",
                    "down" => "ArrowDown",
                    _ => return false,
                };
                // A word had the keyboard: the page goes on.
                self.close_all_popups();
                if let Some(page) = self.web_shown() {
                    page.view.press(key);
                }
                cx.notify();
            }
        }
        true
    }

    pub fn web_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.web.menu.take().is_some() || self.bili_escape(window, cx) {
        } else if self.web.full && window.is_fullscreen() {
            self.toggle_web_full_screen(window, cx);
        } else {
            self.show_address(window, cx);
        }
        cx.notify();
    }

    /// Puts the page where the drawing left room for it, after everything is
    /// drawn.
    pub fn place_web(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.web_shown().is_some();
        let covered =
            self.active_modal.is_some() || self.open_menu.is_some() || self.web.menu.is_some();
        let word = self.active_lookup.is_some();
        let mut taken: Vec<String> = [
            "home", "library", "book", "reader", "comics", "open", "settings",
        ]
        .into_iter()
        .map(|id| self.shortcut_combo(id).to_lowercase())
        .filter(|c| c.contains('+') || c.starts_with('f') && c.len() > 1)
        .collect();
        taken.extend(
            [
                "ctrl+shift+p",
                "ctrl+l",
                "alt+d",
                "ctrl+d",
                "ctrl+r",
                "f5",
                "f11",
                "alt+left",
                "alt+right",
                "ctrl+u",
            ]
            .map(str::to_owned),
        );
        let chapter = self
            .web
            .page
            .as_ref()
            .is_some_and(|p| p.chapter().is_some());
        let form = self.web.page.as_ref();
        let form = form.is_some_and(|p| matches!(p.kind, Kind::SignIn));
        if word || self.web.menu.is_some() || self.web.full || chapter || form {
            taken.push("escape".to_owned());
        }
        if chapter {
            let turns = [
                "left", "right", "space", "pageup", "pagedown", "home", "end",
            ];
            taken.extend(turns.map(str::to_owned));
        }
        *self.web.taken.borrow_mut() = taken;
        let area = self.web.area;
        let app_above = std::mem::take(&mut *self.web.above.borrow_mut());
        self.web.app_above = app_above.clone();
        let mascot_above = self.web.mascot_above.borrow().clone();
        self.web.applied_mascot_above = mascot_above.clone();
        let mut above = app_above;
        above.extend(mascot_above);
        self.web.covered = above.iter().map(|a| a.0).collect();
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        let screen = window.scale_factor();
        let ready = page.chapter().is_none_or(|c| c.is_ready());
        if shown && page.failed.is_none() && ready {
            page.view.place(area, screen, &above);
            page.view.show(true);
        } else if shown && page.failed.is_none() {
            page.view.place(area, screen, &[]);
            page.view.park(screen);
        } else {
            page.view.show(false);
        }
        page.view.enable(!covered);
        self.place_web_keyboard(covered || word, window, cx);
    }

    /// Re-apply web view click-through holes when `MascotOverlayView` repaints
    /// independently of `YeduApp::render`.
    pub fn sync_mascot_web_holes(&mut self, window: &mut Window) {
        let mascot_above = self.web.mascot_above.borrow().clone();
        if mascot_above == self.web.applied_mascot_above {
            return;
        }
        self.web.applied_mascot_above = mascot_above.clone();
        let shown = self.web_shown().is_some();
        let area = self.web.area;
        let mut above = self.web.app_above.clone();
        above.extend(mascot_above);
        self.web.covered = above.iter().map(|a| a.0).collect();
        let Some(page) = self.web.page.as_mut() else {
            return;
        };
        let screen = window.scale_factor();
        let ready = page.chapter().is_none_or(|c| c.is_ready());
        if shown && page.failed.is_none() && ready {
            page.view.place(area, screen, &above);
        }
    }
}
