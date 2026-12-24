//! The comic reader's state, and the threads that prepare its pages
//! (docs/comics-plan.md §5). Drawing is in `views/comic.rs`.

use crate::app::{Route, YeduApp};
use crate::dict_popup::CardPicture;
use crate::motion::ease_out_cubic;
use crate::reader_state::{WordHighlightMode, highlight_status_visible, word_mark_cache_rev};
use crate::text_input::TextInput;
use crate::views::reader::LookupAnchor;
use gpui::{
    AppContext, Bounds, Context, Entity, Pixels, Point, RenderImage, Window, point, px, size,
};
use hanstat::anki::{Knowledge, Status};
use hanstat::comics::{Book, Comic, shelf};
use hanstat::ocr::{self, OcrError};
use hanstat_analysis::reader_words::ChineseCutter;
use hanstat_comics::book::Input;
use hanstat_comics::bubbles::{Direction, korean_space_always};
use hanstat_comics::mokuro::Volume;
use hanstat_comics::pages::{self, Fit, Size, Strip, View};
use hanstat_comics::reading::{PageBubble, TextCache, Wanted, language, page_text, picture_hash};
use hanstat_comics::store::Mode;
use hanstat_comics::text::Rect;
use hanstat_comics::{panels, picture};
use hanstat_reading_core::lang::Lang;
use image::{Frame, RgbaImage};
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Rows of a page's picture that go to the graphics card together.
pub const TILE: u32 = 1024;
/// No picture is made wider; larger ones are stretched.
const WIDEST: u32 = 4096;
/// Decoded pages kept for zooming and text recognition.
const DECODED: usize = 192 << 20;
const AHEAD: usize = 2;
const BEHIND: usize = 1;
/// Text recognition waits this long after a page turn or a scroll.
const QUIET: Duration = Duration::from_millis(150);
/// A picture is made anew this long after the last zoom step.
const SETTLED: Duration = Duration::from_millis(120);
pub const TURN: Duration = Duration::from_millis(160);
/// The way to a panel and back.
const FLIGHT: Duration = Duration::from_millis(200);
/// A panel that would not grow by this much is not worth the way.
pub const GROWN: f32 = 1.1;
/// The largest a panel is made: this many screen pixels for one of the
/// picture's, or it is only a blur.
const SHARP: f32 = 2.0;
/// But this much next to the page at least, and at most.
const CLOSER: (f32, f32) = (1.5, 2.5);

/// How large a panel gets at most: `native` where the picture's pixels are the
/// screen's, `page` where the whole page fits.
pub fn panel_zoom(native: f32, page: f32) -> f32 {
    (native * SHARP).clamp(page * CLOSER.0, page * CLOSER.1)
}

pub const FADE: Duration = Duration::from_millis(120);
const BARS: Duration = Duration::from_secs(2);
/// How far one notch of a wheel scrolls.
const NOTCH_LINE: f32 = 40.0;
/// The panel with the page's text.
pub const PANEL: f32 = 340.0;
/// Before the site's name, in place of a comic's id.
const WEBSITE: &str = "web:";

// ---------------------------------------------------------------- threads

#[derive(Clone, Copy, PartialEq)]
struct Want {
    page: usize,
    /// In screen pixels; `None` while the page's size is not known.
    width: Option<u32>,
    shown: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Ask {
    lang: Lang,
    direction: Direction,
    engine: ocr::Engine,
    epoch: u64,
}

enum Step {
    Decode,
    Draw(u32, bool),
}

struct Queue {
    stop: bool,
    wants: Vec<Want>,
    busy: HashSet<usize>,
    broken: HashSet<usize>,
    /// Width of the picture handed over, and whether it is the sharp one.
    drawn: HashMap<usize, (u32, bool)>,
    decoded: HashMap<usize, Arc<RgbaImage>>,
    /// Pages whose panels were looked for.
    framed: HashSet<usize>,
    measure: bool,
    read: Vec<usize>,
    have: HashSet<usize>,
    quiet: Instant,
    ask: Ask,
}

impl Queue {
    fn next(&self) -> Option<(usize, Step)> {
        let free = |w: &&Want| !self.busy.contains(&w.page) && !self.broken.contains(&w.page);
        let decode = |w: &Want| !self.decoded.contains_key(&w.page);
        // Something to look at first, then everything sharp.
        for w in self.wants.iter().filter(free).filter(|w| w.shown) {
            match w.width {
                None if decode(w) => return Some((w.page, Step::Decode)),
                Some(width) if !self.drawn.contains_key(&w.page) => {
                    return Some((w.page, Step::Draw(width, false)));
                }
                _ => {}
            }
        }
        self.wants.iter().filter(free).find_map(|w| match w.width {
            None => decode(w).then_some((w.page, Step::Decode)),
            Some(width) => (self.drawn.get(&w.page) != Some(&(width, true)))
                .then_some((w.page, Step::Draw(width, true))),
        })
    }

    /// Keeps decoded pages within their room, the least urgent go first.
    fn shrink(&mut self) {
        let wants = &self.wants;
        self.decoded
            .retain(|page, _| wants.iter().any(|w| w.page == *page));
        let mut held: usize = self.decoded.values().map(|d| d.as_raw().len()).sum();
        for w in self.wants.iter().rev().filter(|w| !w.shown) {
            if held <= DECODED {
                break;
            }
            if let Some(d) = self.decoded.remove(&w.page) {
                held -= d.as_raw().len();
            }
        }
    }
}

struct Work {
    book: Mutex<Book>,
    comic: String,
    given: Option<(Volume, Vec<Option<usize>>)>,
    queue: Mutex<Queue>,
    wake: Condvar,
    out: async_channel::Sender<Msg>,
}

enum Msg {
    Size(usize, (u32, u32)),
    Sizes(Vec<Size>),
    Picture(usize, Drawn),
    Frames(usize, Vec<Rect>),
    Broken(usize, String),
    Reading(usize),
    Text(usize, u64, Result<Vec<PageBubble>, OcrError>),
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Work {
    fn change(&self, change: impl FnOnce(&mut Queue)) {
        change(&mut locked(&self.queue));
        self.wake.notify_all();
    }

    fn bytes(&self, page: usize) -> Result<Vec<u8>, String> {
        locked(&self.book).page(page)
    }

    fn decoded(&self, page: usize, bytes: Option<&[u8]>) -> Result<Arc<RgbaImage>, String> {
        if let Some(kept) = locked(&self.queue).decoded.get(&page) {
            return Ok(kept.clone());
        }
        let image = match bytes {
            Some(bytes) => picture::decode(bytes)?,
            None => picture::decode(&self.bytes(page)?)?,
        };
        let image = Arc::new(picture::on_white(image));
        let mut queue = locked(&self.queue);
        queue.decoded.insert(page, image.clone());
        queue.shrink();
        Ok(image)
    }

    fn pictures(&self) {
        loop {
            let (page, step) = {
                let mut queue = locked(&self.queue);
                loop {
                    if queue.stop {
                        return;
                    }
                    if let Some((page, step)) = queue.next() {
                        queue.busy.insert(page);
                        break (page, step);
                    }
                    queue = self.wake.wait(queue).unwrap_or_else(|e| e.into_inner());
                }
            };
            let mut whole = None;
            let result = self.decoded(page, None).map(|image| match step {
                Step::Decode => Msg::Size(page, image.dimensions()),
                Step::Draw(width, sharp) => {
                    // As it is in the file: nothing to sharpen.
                    let sharp = sharp || width >= image.width();
                    whole = sharp.then(|| Arc::clone(&image));
                    let (height, tiles) = picture::bgra_tiles(&image, width, TILE, sharp);
                    let tiles = tiles
                        .into_iter()
                        .map(|t| Arc::new(RenderImage::new(vec![Frame::new(t)])))
                        .collect();
                    Msg::Picture(
                        page,
                        Drawn {
                            asked: width,
                            width: width.clamp(1, image.width()),
                            height,
                            sharp,
                            tiles,
                            warm: 0,
                        },
                    )
                }
            });
            let whole = {
                let mut queue = locked(&self.queue);
                queue.busy.remove(&page);
                match &result {
                    Ok(Msg::Picture(_, d)) => {
                        queue.drawn.insert(page, (d.asked, d.sharp));
                    }
                    Err(_) => {
                        queue.broken.insert(page);
                    }
                    Ok(_) => {}
                }
                whole.filter(|_| queue.framed.insert(page))
            };
            self.wake.notify_all();
            let msg = result.unwrap_or_else(|e| Msg::Broken(page, e));
            if self.out.send_blocking(msg).is_err() {
                return;
            }
            if let Some(image) = whole {
                let found = panels::frames(image.width(), image.height(), image.as_raw());
                let _ = self.out.send_blocking(Msg::Frames(page, found));
            }
        }
    }

    /// Learns every page's size, which pairs and strips need.
    fn measure(&self, mut sizes: Vec<Size>, cache: Option<TextCache>) {
        {
            let mut queue = locked(&self.queue);
            while !queue.measure && !queue.stop {
                queue = self.wake.wait(queue).unwrap_or_else(|e| e.into_inner());
            }
        }
        let mut told = Instant::now();
        for page in 0..sizes.len() {
            if locked(&self.queue).stop {
                return;
            }
            if sizes[page].is_some() {
                continue;
            }
            // A broken page stays unknown.
            sizes[page] = self
                .bytes(page)
                .and_then(|bytes| picture::size(&bytes))
                .ok();
            if told.elapsed() > Duration::from_millis(250) {
                told = Instant::now();
                let _ = self.out.send_blocking(Msg::Sizes(sizes.clone()));
            }
        }
        if let Some(cache) = cache {
            cache.keep_sizes(&self.comic, &sizes);
        }
        let _ = self.out.send_blocking(Msg::Sizes(sizes));
    }

    fn words(&self) {
        let cache = shelf().texts().ok();
        if let Some(cache) = &cache {
            cache.trim();
        }
        loop {
            let (page, ask) = {
                let mut queue = locked(&self.queue);
                loop {
                    if queue.stop {
                        return;
                    }
                    let next = queue.read.iter().find(|p| !queue.have.contains(p));
                    let left = queue.quiet.saturating_duration_since(Instant::now());
                    queue = match next {
                        Some(&page) if left.is_zero() => break (page, queue.ask),
                        Some(_) => {
                            self.wake
                                .wait_timeout(queue, left)
                                .unwrap_or_else(|e| e.into_inner())
                                .0
                        }
                        None => self.wake.wait(queue).unwrap_or_else(|e| e.into_inner()),
                    };
                }
            };
            let _ = self.out.send_blocking(Msg::Reading(page));
            let found = self.text(page, ask, cache.as_ref());
            {
                let mut queue = locked(&self.queue);
                if queue.ask.epoch == ask.epoch {
                    queue.have.insert(page);
                }
            }
            let msg = Msg::Text(page, ask.epoch, found);
            if self.out.send_blocking(msg).is_err() {
                return;
            }
        }
    }

    fn text(
        &self,
        page: usize,
        ask: Ask,
        cache: Option<&TextCache>,
    ) -> Result<Vec<PageBubble>, OcrError> {
        let bytes = self.bytes(page).map_err(OcrError::Failed)?;
        let size = picture::size(&bytes).map_err(OcrError::Failed)?;
        let corrections = shelf()
            .store()
            .and_then(|s| s.corrections(&self.comic, page as u32))
            .unwrap_or_default();
        let kiwi = ask.lang.is_ko().then(crate::reader_state::reader_kiwi);
        let by_kiwi;
        let korean_space: &dyn Fn(&str, &str) -> bool = match kiwi.flatten() {
            Some(kiwi) => {
                by_kiwi = move |a: &str, b: &str| ocr::korean_space(kiwi, a, b);
                &by_kiwi
            }
            None => &korean_space_always,
        };
        let given = self
            .given
            .as_ref()
            .and_then(|(volume, pages)| Some((volume, pages.get(page).copied().flatten()?)));
        // Both of these need the pixels, and only if nothing is kept.
        let pixels = OnceCell::new();
        let pixels = || -> Result<Arc<ocr::Page>, OcrError> {
            if let Some(page) = pixels.get() {
                return Ok(Arc::clone(page));
            }
            let image = self.decoded(page, Some(&bytes)).map_err(OcrError::Failed)?;
            let (width, height) = image.dimensions();
            let page = ocr::Page::new(width, height, picture::rgb(&image));
            let page = Arc::new(page.map_err(OcrError::Failed)?);
            Ok(Arc::clone(pixels.get_or_init(|| page)))
        };
        page_text(
            cache,
            &Wanted {
                hash: &picture_hash(&bytes),
                size,
                engine: ask.engine.id(ask.lang),
                lang: ask.lang,
                direction: ask.direction,
                given,
                korean_space,
                corrections: &corrections,
            },
            &mut || {
                let page = pixels()?;
                Ok(panels::panels(size.0, size.1, &page.rgb, ask.direction))
            },
            &mut || ocr::read(ask.engine, pixels()?, ask.lang),
        )
    }
}

// ------------------------------------------------------------------ state

/// A page's picture at the size it is shown.
pub struct Drawn {
    asked: u32,
    pub width: u32,
    pub height: u32,
    sharp: bool,
    /// From the top, each [`TILE`] rows high but the last.
    pub tiles: Vec<Arc<RenderImage>>,
    /// How many of them were sent to the graphics card ahead.
    warm: usize,
}

/// Lines and boxes over a page's words, in picture pixels.
pub type Marks = Vec<(Status, bool, Vec<Rect>)>;

#[derive(Default)]
pub struct PageWords {
    pub bubbles: Arc<Vec<PageBubble>>,
    pub marks: Arc<Marks>,
    pub marked: Option<MarkKey>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct MarkKey {
    /// Counts changes of known words and names.
    rev: u64,
    known: (usize, usize),
    mode: WordHighlightMode,
    forms: bool,
    mask: u8,
}

pub struct Turn {
    /// The pages that leave.
    pub from: usize,
    /// Whether the new ones come from the right.
    pub from_right: bool,
    pub started: Instant,
}

/// Zoomed in on a panel, until the next click.
struct Near {
    /// In the pixels of the pages shown, or in a strip's column widths.
    part: Rect,
    /// The scale that shows one pixel of the picture on one of the screen.
    native: f32,
    /// What the click comes back to.
    zoom: f32,
    view: Option<View>,
    strip_x: f32,
    place: (usize, f32),
    /// A strip was scrolled since: back out from where it is now.
    moved: bool,
}

struct Flight {
    from: View,
    to: View,
    started: Instant,
    back: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Menu {
    Language,
    View,
}

pub struct Editing {
    pub page: usize,
    pub key: String,
    pub input: Entity<TextInput>,
}

pub struct Drag {
    pub start: Point<Pixels>,
    pub last: Point<Pixels>,
    pub moved: bool,
}

pub struct ComicReader {
    pub comic: Comic,
    /// The volume after this one.
    pub next: Option<Comic>,
    pub lang: Lang,
    /// `lang` is only what the last comic was in.
    guessed: bool,
    /// The user chose the direction while this was open.
    direction_chosen: bool,
    pub sizes: Vec<Size>,
    groups: Vec<Range<usize>>,
    pub strip: Strip,
    pub fit: Fit,
    pub zoom: f32,
    pub page: usize,
    /// How far down its page the top of the screen is, in a strip.
    pub offset: f32,
    /// A strip's left edge once it is wider than the screen.
    strip_x: f32,
    /// Where the pages are once they were moved.
    view: Option<View>,
    near: Option<Near>,
    flight: Option<Flight>,
    /// The panels of pages, in picture pixels.
    frames: HashMap<usize, Vec<Rect>>,
    /// The page area, in window coordinates, and the screen's scale.
    pub area: Bounds<Pixels>,
    pub screen: f32,
    pub drawn: HashMap<usize, Drawn>,
    pub words: HashMap<usize, PageWords>,
    pub broken: HashMap<usize, String>,
    pub problem: Option<OcrError>,
    pub reading: Option<usize>,
    pub turn: Option<Turn>,
    back: bool,
    /// What is left of a wheel's scroll, and when it was moved last.
    glide: f32,
    pub glided: Instant,
    /// Wheel turns that could not move the page any further.
    push: f32,
    zoomed_at: Instant,
    pub bars: bool,
    pub bars_changed: Instant,
    bars_seq: u64,
    pub over_bars: bool,
    pub panel: bool,
    pub menu: Option<Menu>,
    /// A bubble chosen in the panel: page and number.
    pub selected: Option<(usize, usize)>,
    pub editing: Option<Editing>,
    pub drag: Option<Drag>,
    pub sliding: bool,
    pub slider: Bounds<Pixels>,
    /// Entered full screen here, so leaving ends it.
    pub full_screen: bool,
    place_seq: u64,
    cutter: Option<(usize, Arc<ChineseCutter>)>,
    work: Arc<Work>,
}

impl Drop for ComicReader {
    fn drop(&mut self) {
        self.work.change(|q| q.stop = true);
    }
}

struct Loaded {
    comic: Comic,
    next: Option<Comic>,
    book: Book,
    given: Option<Volume>,
    sizes: Vec<Size>,
}

fn load(id: &str) -> Result<Loaded, String> {
    let store = shelf().store()?;
    let comic = store
        .get(id)?
        .ok_or("This comic is no longer in the list.")?;
    let (book, given) = hanstat::comics::open(&comic, &mut |_, _| true)?;
    let mut sizes = shelf()
        .texts()
        .map(|c| c.sizes(&comic.id))
        .unwrap_or_default();
    sizes.resize(book.len(), None);
    let next = store.after(&comic).ok().flatten();
    Ok(Loaded {
        comic,
        next,
        book,
        given,
        sizes,
    })
}

/// A picture of a website, as a comic of one page that is in no list.
fn load_picture(url: &str, title: String, picture: &Path) -> Result<Loaded, String> {
    let dir = picture.parent().ok_or("There is no picture.")?;
    let book = Book::open(Input::at(dir)?, dir, &mut |_, _| true)?;
    let site = hanstat_comics::web::site(url).unwrap_or_default();
    let lang = shelf().store().and_then(|s| s.site_language(url));
    let lang = lang.ok().flatten();
    let comic = Comic {
        id: format!("{WEBSITE}{site}"),
        title: if title.trim().is_empty() { site } else { title },
        series: String::new(),
        series_key: String::new(),
        volume: Vec::new(),
        right_to_left: lang.as_deref() == Some(Lang::Ja.tag()),
        lang,
        mode: Mode::Single,
        shift: false,
        pages: 1,
        kind: "folder".into(),
        location: dir.to_string_lossy().into_owned(),
        copied: true,
        text: None,
        volume_uuid: None,
        added: 0,
        opened: None,
        finished: None,
        page: 0,
        offset: 0.0,
        placed: 0,
        changed: 0,
    };
    Ok(Loaded {
        comic,
        next: None,
        sizes: vec![None; book.len()],
        book,
        given: None,
    })
}

impl ComicReader {
    /// A picture from the browser window, gone once it is left.
    pub fn is_website(&self) -> bool {
        self.comic.id.starts_with(WEBSITE)
    }

    fn new(loaded: Loaded, app: &YeduApp, cx: &mut Context<YeduApp>) -> Self {
        let Loaded {
            comic,
            next,
            book,
            given,
            sizes,
        } = loaded;
        let kept = &app.store.settings.comics_reader;
        let saved = |tag: &Option<String>| tag.as_deref().and_then(Lang::from_code);
        let known = saved(&comic.lang).or(given.as_ref().map(|_| Lang::Ja));
        let lang = known.or(saved(&kept.lang)).unwrap_or(Lang::Zh);
        let given = given.map(|volume| {
            let pages = volume.matched(&book.page_names());
            (volume, pages)
        });
        let (out, inbox) = async_channel::unbounded();
        let now = Instant::now();
        let work = Arc::new(Work {
            comic: comic.id.clone(),
            book: Mutex::new(book),
            given,
            queue: Mutex::new(Queue {
                stop: false,
                wants: Vec::new(),
                busy: HashSet::new(),
                broken: HashSet::new(),
                drawn: HashMap::new(),
                decoded: HashMap::new(),
                framed: HashSet::new(),
                measure: false,
                read: Vec::new(),
                have: HashSet::new(),
                quiet: now,
                ask: Ask {
                    lang,
                    direction: direction(&comic),
                    engine: ocr::engine_for(app.store.settings.comics_ocr, lang),
                    epoch: 0,
                },
            }),
            wake: Condvar::new(),
            out,
        });
        for name in ["comic-page-1", "comic-page-2", "comic-words", "comic-sizes"] {
            let (work, sizes) = (Arc::clone(&work), sizes.clone());
            let started =
                std::thread::Builder::new()
                    .name(name.to_owned())
                    .spawn(move || match name {
                        "comic-words" => work.words(),
                        "comic-sizes" => work.measure(sizes, shelf().texts().ok()),
                        _ => work.pictures(),
                    });
            if let Err(e) = started {
                log_failed(name, &e);
            }
        }
        let id = comic.id.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(msg) = inbox.recv().await {
                let more: Vec<Msg> = std::iter::from_fn(|| inbox.try_recv().ok()).collect();
                let alive = this.update(cx, |app, cx| {
                    let open = app.comic.as_ref().is_some_and(|c| c.comic.id == id);
                    if open {
                        app.comic_news(std::iter::once(msg).chain(more), cx);
                    }
                    open
                });
                if !matches!(alive, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
        let pages = sizes.len();
        let mut this = Self {
            page: (comic.page as usize).min(pages.saturating_sub(1)),
            offset: comic.offset,
            zoom: if comic.mode == Mode::Strip {
                kept.strip_zoom.clamp(0.25, 4.0)
            } else {
                1.0
            },
            fit: Fit::from_tag(&kept.fit),
            next,
            lang,
            guessed: known.is_none(),
            direction_chosen: false,
            sizes,
            groups: Vec::new(),
            strip: Strip::default(),
            strip_x: 0.0,
            view: None,
            near: None,
            flight: None,
            frames: HashMap::new(),
            area: Bounds::default(),
            screen: 1.0,
            drawn: HashMap::new(),
            words: HashMap::new(),
            broken: HashMap::new(),
            problem: None,
            reading: None,
            turn: None,
            back: false,
            glide: 0.0,
            glided: now,
            push: 0.0,
            zoomed_at: now - SETTLED,
            bars: true,
            bars_changed: now - FADE,
            bars_seq: 0,
            over_bars: false,
            panel: false,
            menu: None,
            selected: None,
            editing: None,
            drag: None,
            sliding: false,
            slider: Bounds::default(),
            full_screen: false,
            place_seq: 0,
            cutter: None,
            work,
            comic,
        };
        this.arrange();
        this
    }

    pub fn is_strip(&self) -> bool {
        self.comic.mode == Mode::Strip
    }

    fn rtl(&self) -> bool {
        self.comic.right_to_left && !self.is_strip()
    }

    /// The pages again in pairs or in a strip.
    fn arrange(&mut self) {
        self.strip = Strip::new(&self.sizes);
        self.groups = pages::groups(
            &self.sizes,
            self.comic.mode == Mode::Spread,
            self.comic.shift,
        );
        if self.comic.mode != Mode::Single {
            self.work.change(|q| q.measure = true);
        }
    }

    fn area_size(&self) -> (f32, f32) {
        (
            f32::from(self.area.size.width).max(1.0),
            f32::from(self.area.size.height).max(1.0),
        )
    }

    // ----- where pages are

    /// A strip's width on the screen.
    fn column(&self) -> f32 {
        let (w, h) = self.area_size();
        (h * 0.75).max(480.0).min(w) * self.zoom
    }

    /// The size of a group in picture pixels, where its pages are in it, and
    /// where it is on the screen before the reader moves it.
    fn group(&self, group: usize) -> ((f32, f32), Vec<Rect>, View) {
        let range = self.groups.get(group).cloned().unwrap_or(0..0);
        let sizes: Vec<(u32, u32)> = self.sizes[range]
            .iter()
            .map(|s| s.unwrap_or((1000, 1500)))
            .collect();
        let (whole, places) = pages::side_by_side(&sizes, self.rtl());
        let area = self.area_size();
        let fitted = View::fitted(self.fit, whole, area, 1.0 / self.screen, self.rtl());
        let start = View {
            scale: fitted.scale * self.zoom,
            x: if self.rtl() { f32::MIN } else { 0.0 },
            y: 0.0,
        };
        (whole, places, start.settled(whole, area))
    }

    pub fn group_now(&self) -> usize {
        pages::group_of(&self.groups, self.page)
    }

    /// The pages of a group on the screen, from the page area's corner.
    pub fn places_of(&self, group: usize) -> Vec<(usize, Rect)> {
        let (_, places, start) = self.group(group);
        let view = if group == self.group_now() {
            self.view.unwrap_or(start)
        } else {
            start
        };
        let first = self.groups.get(group).map_or(0, |g| g.start);
        let on_screen = |r: &Rect| {
            Rect::new(
                r.x0 * view.scale + view.x,
                r.y0 * view.scale + view.y,
                r.x1 * view.scale + view.x,
                r.y1 * view.scale + view.y,
            )
        };
        places
            .iter()
            .enumerate()
            .map(|(i, r)| (first + i, on_screen(r)))
            .collect()
    }

    fn strip_y(&self) -> f64 {
        self.strip.at(self.page, self.offset) * f64::from(self.column())
    }

    fn strip_left(&self) -> f32 {
        let free = self.area_size().0 - self.column();
        if free >= 0.0 {
            free / 2.0
        } else {
            self.strip_x.clamp(free, 0.0)
        }
    }

    /// The pages on the screen now.
    pub fn places(&self) -> Vec<(usize, Rect)> {
        if !self.is_strip() {
            return self.places_of(self.group_now());
        }
        let (column, y, left) = (f64::from(self.column()), self.strip_y(), self.strip_left());
        self.shown()
            .map(|page| {
                let top = (self.strip.top(page) * column - y) as f32;
                let end = (self.strip.top(page + 1) * column - y) as f32;
                (page, Rect::new(left, top, left + column as f32, end))
            })
            .collect()
    }

    pub fn shown(&self) -> Range<usize> {
        if !self.is_strip() {
            return self.groups.get(self.group_now()).cloned().unwrap_or(0..0);
        }
        let (column, y) = (f64::from(self.column()), self.strip_y());
        let height = f64::from(self.area_size().1);
        self.strip.between(y / column, (y + height - 1.0) / column)
    }

    /// The page under a point of the window, and where on its picture.
    fn picture_at(&self, at: Point<Pixels>) -> Option<(usize, f32, f32)> {
        if self.turn.is_some() || self.flight.is_some() {
            return None;
        }
        let (x, y) = (
            f32::from(at.x - self.area.origin.x),
            f32::from(at.y - self.area.origin.y),
        );
        let (page, place) = self
            .places()
            .into_iter()
            .find(|(_, place)| place.contains(x, y))?;
        let (width, height) = self.sizes[page]?;
        Some((
            page,
            (x - place.x0) / place.width() * width as f32,
            (y - place.y0) / place.height() * height as f32,
        ))
    }

    /// The bubble and byte under a point of the window.
    pub fn text_at(&self, at: Point<Pixels>) -> Option<(usize, usize, usize)> {
        let (page, x, y) = self.picture_at(at)?;
        let bubbles = self.words.get(&page)?.bubbles.iter().map(|b| &b.bubble);
        let (bubble, byte) = hanstat_comics::bubbles::at(bubbles, x, y, 0.0)?;
        Some((page, bubble, byte))
    }

    /// The panel a bubble is in, for a card.
    pub fn card_picture(&self, page: usize, bubble: usize) -> Option<CardPicture> {
        let text = self.words.get(&page)?.bubbles.get(bubble)?.bubble.rect;
        let frames = self.frames.get(&page).cloned();
        let work = Arc::clone(&self.work);
        Some(CardPicture::new(move || {
            let image = work.decoded(page, None)?;
            hanstat_comics::card::of_page(&image, frames.as_deref(), &text)
        }))
    }

    /// Where a page's picture pixels are in the window: the corner of the
    /// page, and the size of one.
    pub fn on_screen(&self, page: usize) -> Option<(Point<Pixels>, f32)> {
        let place = self.places().into_iter().find(|p| p.0 == page)?.1;
        let scale = place.width() / self.sizes[page]?.0.max(1) as f32;
        let corner = point(
            self.area.origin.x + px(place.x0),
            self.area.origin.y + px(place.y0),
        );
        Some((corner, scale))
    }

    // ----- what to prepare

    /// Tells the threads what is needed now. Pictures no longer needed go to
    /// `retired`.
    fn request(&mut self, retired: &mut Vec<Arc<RenderImage>>) {
        if self.sizes.is_empty() || self.area.size.width <= px(1.0) {
            return;
        }
        let shown = self.shown();
        let pair = if self.comic.mode == Mode::Spread {
            2
        } else {
            1
        };
        let order = pages::around(
            self.sizes.len(),
            shown.clone(),
            AHEAD * pair,
            BEHIND * pair,
            self.back,
        );
        let column = self.column();
        let on_screen: HashMap<usize, f32> = if self.is_strip() {
            order.iter().map(|&p| (p, column)).collect()
        } else {
            let mut groups: Vec<usize> = order
                .iter()
                .map(|&p| pages::group_of(&self.groups, p))
                .collect();
            groups.dedup();
            groups
                .into_iter()
                .flat_map(|g| self.places_of(g))
                .map(|(p, r)| (p, r.width()))
                .collect()
        };
        let wants: Vec<Want> = order
            .iter()
            .map(|&page| Want {
                page,
                width: self.sizes[page].map(|(width, _)| {
                    let wide = on_screen.get(&page).copied().unwrap_or(1.0) * self.screen;
                    (wide.round() as u32).clamp(1, width.clamp(1, WIDEST))
                }),
                shown: shown.contains(&page),
            })
            .collect();
        let gone: Vec<usize> = self
            .drawn
            .keys()
            .filter(|p| {
                !order.contains(p)
                    && self
                        .turn
                        .as_ref()
                        .is_none_or(|t| !self.groups.get(t.from).is_some_and(|g| g.contains(p)))
            })
            .copied()
            .collect();
        for page in &gone {
            if let Some(drawn) = self.drawn.remove(page) {
                retired.extend(drawn.tiles);
            }
        }
        // On a battery only what is being looked at.
        let read = if hanstat::comics::on_battery() {
            shown.collect()
        } else {
            order
        };
        let settled = self.zoomed_at.elapsed() >= SETTLED;
        self.work.change(|q| {
            q.drawn.retain(|p, _| !gone.contains(p));
            if settled
                || q.wants
                    .iter()
                    .map(|w| w.page)
                    .ne(wants.iter().map(|w| w.page))
            {
                q.wants = wants;
            }
            q.shrink();
            q.read = read;
        });
    }

    fn quiet(&self) {
        self.work.change(|q| q.quiet = Instant::now() + QUIET);
    }

    /// Reads the text again: another language, engine or direction.
    fn read_again(&mut self, engine: ocr::Engine) {
        self.words.clear();
        self.problem = None;
        self.selected = None;
        self.editing = None;
        let (lang, direction) = (self.lang, direction(&self.comic));
        self.work.change(|q| {
            q.have.clear();
            q.ask = Ask {
                lang,
                direction,
                engine,
                epoch: q.ask.epoch + 1,
            };
        });
    }

    // ----- panels

    /// The size of what [`Self::now`] is a view of.
    fn content(&self) -> (f32, f32) {
        if self.is_strip() {
            (1.0, self.strip.height() as f32)
        } else {
            self.group(self.group_now()).0
        }
    }

    /// What is on the screen: of the pages shown, or of a strip whose column
    /// is 1 wide.
    fn now(&self) -> View {
        if self.is_strip() {
            View {
                scale: self.column(),
                x: self.strip_left(),
                y: -self.strip_y() as f32,
            }
        } else {
            self.view.unwrap_or_else(|| self.group(self.group_now()).2)
        }
    }

    fn put(&mut self, view: View) {
        if self.is_strip() {
            self.zoom *= view.scale / self.column();
            self.strip_x = view.x;
            let y = f64::from((-view.y / view.scale).max(0.0));
            (self.page, self.offset) = self.strip.place(y);
        } else {
            self.view = Some(view);
        }
    }

    /// The panel under a point, as [`Self::content`] measures.
    fn part_at(&self, at: Point<Pixels>) -> Option<(Rect, f32)> {
        let (page, x, y) = self.picture_at(at)?;
        let r = panels::frame_at(self.frames.get(&page)?, x, y)?;
        let width = self.sizes[page]?.0.max(1) as f32;
        let (scale, left, top) = if self.is_strip() {
            (1.0 / width, 0.0, self.strip.top(page) as f32)
        } else {
            let (_, places, _) = self.group(self.group_now());
            let place = places.get(page - self.shown().start)?;
            (place.width() / width, place.x0, place.y0)
        };
        let part = Rect::new(
            left + r.x0 * scale,
            top + r.y0 * scale,
            left + r.x1 * scale,
            top + r.y1 * scale,
        );
        Some((part, 1.0 / (scale * self.screen)))
    }

    /// The picture is there, but its panels are not known yet.
    fn frames_awaited(&self, at: Point<Pixels>) -> bool {
        self.picture_at(at).is_some_and(|(page, ..)| {
            !self.frames.contains_key(&page) && !self.broken.contains_key(&page)
        })
    }

    fn aim(&self, part: Rect, native: f32) -> View {
        let page = if self.is_strip() {
            self.column() / self.zoom
        } else {
            let (_, _, start) = self.group(self.group_now());
            start.scale / self.zoom
        };
        View::on(
            part,
            self.content(),
            self.area_size(),
            panel_zoom(native, page),
        )
    }

    /// Goes to a panel, if it is any larger there. The pictures for the way's
    /// end are asked for now.
    fn approach(
        &mut self,
        (part, native): (Rect, f32),
        retired: &mut Vec<Arc<RenderImage>>,
    ) -> bool {
        let (from, to) = (self.now(), self.aim(part, native));
        if to.scale < from.scale * GROWN {
            return false;
        }
        self.near = Some(Near {
            part,
            native,
            zoom: self.zoom,
            view: self.view,
            strip_x: self.strip_x,
            place: (self.page, self.offset),
            moved: false,
        });
        self.fly(from, to, false, retired);
        true
    }

    /// Back to where the reader was before.
    fn withdraw(&mut self, retired: &mut Vec<Arc<RenderImage>>) {
        let Some(near) = &self.near else {
            return;
        };
        let from = self.now();
        let to = if !self.is_strip() {
            near.view.unwrap_or_else(|| self.group(self.group_now()).2)
        } else {
            let scale = self.column() / self.zoom * near.zoom;
            if near.moved {
                let (w, h) = self.area_size();
                from.zoomed(self.content(), (w, h), (w / 2.0, h / 2.0), scale)
            } else {
                let y = self.strip.at(near.place.0, near.place.1);
                View {
                    scale,
                    x: near.strip_x,
                    y: -(y * f64::from(scale)) as f32,
                }
                .settled(self.content(), self.area_size())
            }
        };
        self.fly(from, to, true, retired);
    }

    fn fly(&mut self, from: View, to: View, back: bool, retired: &mut Vec<Arc<RenderImage>>) {
        self.glide = 0.0;
        self.put(to);
        self.request(retired);
        self.put(from);
        self.flight = Some(Flight {
            from,
            to,
            started: Instant::now(),
            back,
        });
        self.quiet();
    }

    /// One step on the way; `true` at its end.
    fn flown(&mut self, at_once: bool) -> bool {
        let Some(f) = &self.flight else {
            return false;
        };
        let passed = f.started.elapsed().as_secs_f32() / FLIGHT.as_secs_f32();
        if passed < 1.0 && !at_once {
            self.put(f.from.towards(f.to, ease_out_cubic(passed)));
            return false;
        }
        let (to, back) = (f.to, f.back);
        self.flight = None;
        self.put(to);
        if back && let Some(near) = self.near.take() {
            self.zoom = near.zoom;
            if self.is_strip() {
                if !near.moved {
                    (self.page, self.offset) = near.place;
                }
            } else {
                self.view = near.view;
            }
        }
        true
    }

    /// Forgets the panel, before the pages change in another way.
    fn leave_panel(&mut self) {
        self.flight = None;
        if let Some(near) = self.near.take() {
            self.zoom = near.zoom;
            self.view = near.view;
        }
    }

    /// The screen has another size.
    fn aim_again(&mut self) {
        self.flight = None;
        if let Some(near) = &mut self.near {
            near.view = None;
            near.moved = true;
            let to = self.near.as_ref().map(|n| self.aim(n.part, n.native));
            if let Some(to) = to {
                self.put(to);
            }
        }
    }

    // ----- moving

    fn go(&mut self, page: usize, offset: f32) {
        self.leave_panel();
        self.back = page < self.page;
        self.page = page.min(self.sizes.len().saturating_sub(1));
        self.offset = offset;
        self.view = None;
        self.push = 0.0;
        self.glide = 0.0;
        if self.is_strip() {
            self.scroll(0.0);
        }
        self.quiet();
    }

    /// Moves a strip; whether it could.
    fn scroll(&mut self, by: f32) -> bool {
        let column = f64::from(self.column());
        let height = f64::from(self.area_size().1);
        let end = (self.strip.height() * column - height).max(0.0);
        let from = self.strip_y();
        let to = (from + f64::from(by)).clamp(0.0, end);
        if let Some(near) = &mut self.near {
            near.moved |= (to - from).abs() > 0.5;
        }
        (self.page, self.offset) = self.strip.place(to / column);
        if by != 0.0 {
            self.back = by < 0.0;
        }
        (to - from).abs() > 0.5
    }

    /// Moves what is on the screen; whether it could.
    fn pan(&mut self, dx: f32, dy: f32) -> bool {
        if self.is_strip() {
            let left = self.strip_left();
            self.strip_x = left + dx;
            let moved = (self.strip_left() - left).abs() > 0.5;
            return self.scroll(-dy) || moved;
        }
        let (whole, _, start) = self.group(self.group_now());
        let from = self.view.unwrap_or(start);
        let to = from.moved(whole, self.area_size(), dx, dy);
        let moved = (to.x - from.x).abs() > 0.5 || (to.y - from.y).abs() > 0.5;
        if moved {
            self.view = Some(to);
        }
        moved
    }

    fn zoom_to(&mut self, zoom: f32, at: (f32, f32)) {
        let zoom = zoom.clamp(0.25, 8.0);
        if let Some(near) = &mut self.near {
            near.moved = true;
        }
        if self.is_strip() {
            let (column, y, left) = (self.column(), self.strip_y(), self.strip_left());
            self.zoom = zoom.min(4.0);
            let by = self.column() / column;
            self.strip_x = at.0 - (at.0 - left) * by;
            let y = (y + f64::from(at.1)) * f64::from(by) - f64::from(at.1);
            let end =
                self.strip.height() * f64::from(self.column()) - f64::from(self.area_size().1);
            (self.page, self.offset) = self
                .strip
                .place(y.clamp(0.0, end.max(0.0)) / f64::from(self.column()));
        } else {
            let (whole, _, start) = self.group(self.group_now());
            let view = self.view.unwrap_or(start);
            let by = zoom / self.zoom;
            let page = start.scale / self.zoom;
            let scale = (view.scale * by).clamp(page * 0.25, page * 8.0);
            // The other pages keep theirs while this one shows a panel.
            if self.near.is_none() {
                self.zoom = zoom;
            }
            self.view = Some(view.zoomed(whole, self.area_size(), at, scale));
        }
        self.zoomed_at = Instant::now();
    }

    /// The next step of a wheel's scroll; whether there is more.
    pub fn glide(&mut self) -> bool {
        let passed = self.glided.elapsed().as_secs_f32().min(0.05);
        self.glided = Instant::now();
        if self.glide == 0.0 {
            return false;
        }
        let mut step = self.glide * (1.0 - (-passed * 20.0).exp());
        if self.glide.abs() < 1.0 {
            step = self.glide;
        }
        self.glide -= step;
        if !self.scroll(step) && step.abs() > 1.0 {
            self.glide = 0.0;
        }
        self.quiet();
        self.glide != 0.0
    }

    /// What is saved as the place: a strip that ends counts as read.
    pub fn place(&self) -> (u32, f32) {
        if self.is_strip() {
            let last = self.sizes.len().saturating_sub(1);
            let end = f64::from(self.area_size().1) + self.strip_y() + 2.0;
            if self.page < last && end >= self.strip.height() * f64::from(self.column()) {
                return (last as u32, 0.0);
            }
            return (self.page as u32, self.offset);
        }
        // A pair with the last page is the end.
        let last = self.sizes.len().saturating_sub(1);
        let page = if self.shown().contains(&last) {
            last
        } else {
            self.page
        };
        (page as u32, 0.0)
    }

    /// The next picture to send to the graphics card before it is needed.
    pub fn next_to_warm(&mut self) -> Option<Arc<RenderImage>> {
        let shown = self.shown();
        let pages: Vec<usize> = (shown.end..self.sizes.len())
            .take(AHEAD)
            .chain(shown.start.checked_sub(1))
            .collect();
        for page in pages {
            if let Some(d) = self.drawn.get_mut(&page)
                && let Some(tile) = d.tiles.get(d.warm).filter(|_| d.warm < 3)
            {
                d.warm += 1;
                return Some(tile.clone());
            }
        }
        None
    }

    /// The text of the pages on the screen came with the comic.
    pub fn has_given_text(&self) -> bool {
        let given = self.work.given.as_ref();
        given.is_some_and(|(_, pages)| {
            self.shown()
                .all(|p| pages.get(p).copied().flatten().is_some())
        })
    }

    pub fn page_label(&self) -> String {
        let (shown, all) = (self.shown(), self.sizes.len());
        if self.is_strip() || shown.len() < 2 {
            format!("{} / {all}", self.page + 1)
        } else {
            format!("{}–{} / {all}", shown.start + 1, shown.end)
        }
    }

    pub fn at_end(&self) -> bool {
        self.place().0 as usize + 1 >= self.sizes.len()
    }
}

fn log_failed(what: &str, why: &std::io::Error) {
    eprintln!("could not start {what}: {why}");
}

fn direction(comic: &Comic) -> Direction {
    if comic.right_to_left {
        Direction::RightToLeft
    } else {
        Direction::LeftToRight
    }
}

/// Marks for all bubbles of a page.
pub struct Marking {
    pub bubbles: Arc<Vec<PageBubble>>,
    pub lang: Lang,
    pub known: Arc<Knowledge>,
    pub names: HashSet<String>,
    pub key: MarkKey,
    pub cutter: Option<Arc<ChineseCutter>>,
    pub segmenter: hanstat::segment::SegmenterKind,
}

impl Marking {
    pub fn run(self) -> (Arc<Marks>, Option<Arc<ChineseCutter>>) {
        let cutter = self
            .cutter
            .clone()
            .or_else(|| self.lang.is_zh().then(|| self.new_cutter()).flatten());
        let mut out = Marks::new();
        for b in self.bubbles.iter().map(|b| &b.bubble) {
            let found = crate::reader_state::word_marks(
                &b.text,
                &self.known,
                &self.names,
                self.key.mode,
                self.lang,
                self.key.forms,
                cutter.as_deref(),
            );
            for mark in found.unwrap_or_default() {
                if highlight_status_visible(mark.status, self.key.mask) {
                    out.push((mark.status, b.vertical, b.rects(mark.byte_range)));
                }
            }
        }
        (Arc::new(out), cutter)
    }

    fn new_cutter(&self) -> Option<Arc<ChineseCutter>> {
        let tables = &*hanstat::script::TABLES;
        let (mut traditional, mut simplified) = (0, 0);
        for c in self.bubbles.iter().flat_map(|b| b.bubble.text.chars()) {
            traditional += usize::from(tables.trad_only.contains(&c));
            simplified += usize::from(tables.simp_only.contains(&c));
        }
        let variant = if traditional > simplified {
            hanstat::script::Variant::Traditional
        } else {
            hanstat::script::Variant::Simplified
        };
        let names: Vec<String> = self.names.iter().cloned().collect();
        crate::reader_state::build_chinese_cutter(None, variant, &names, self.segmenter)
    }
}

// -------------------------------------------------------------------- app

impl YeduApp {
    /// The comic on the screen.
    pub fn comic_shown(&self) -> Option<&ComicReader> {
        self.comic.as_ref().filter(|_| self.route == Route::Comics)
    }

    pub fn open_comic(&mut self, id: &str, cx: &mut Context<Self>) {
        let (id, at) = (id.to_owned(), id.to_owned());
        self.comic_opening = self.comic_opening.wrapping_add(1);
        let opening = self.comic_opening;
        // A solid archive is unpacked first.
        self.comics.opening = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(700))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.comics.opening && app.comic_opening == opening {
                    app.push_toast("Opening the comic…", cx);
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { load(&id) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.comic_opening != opening {
                    return;
                }
                match loaded {
                    Ok(loaded) => {
                        // The next volume opens in the same window.
                        let full_screen = app.comic.as_ref().is_some_and(|c| c.full_screen);
                        app.leave_comic(cx);
                        app.comics_opened();
                        app.navigate(Route::Comics, cx);
                        let mut comic = ComicReader::new(loaded, app, cx);
                        comic.full_screen = full_screen;
                        app.comic_full_screen = false;
                        app.comic = Some(comic);
                        app.show_comic_bars(cx);
                    }
                    Err(e) => {
                        app.comics_opened();
                        if e == hanstat::comics::MISSING {
                            app.show_comic_details(&at, true, cx);
                        } else {
                            app.push_toast(e, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Ends the threads and saves the place.
    /// *Look up this page* in the browser window.
    pub fn open_page_picture(
        &mut self,
        url: String,
        title: String,
        picture: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.comic_opening = self.comic_opening.wrapping_add(1);
        let opening = self.comic_opening;
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { load_picture(&url, title, &picture) })
                .await;
            let _ = this.update(cx, |app, cx| match loaded {
                Ok(loaded) if app.comic_opening == opening => {
                    app.leave_comic(cx);
                    app.comics_opened();
                    app.navigate(Route::Comics, cx);
                    app.comic = Some(ComicReader::new(loaded, app, cx));
                    app.show_comic_bars(cx);
                    cx.activate(true);
                }
                Ok(_) => {}
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn leave_comic(&mut self, cx: &mut Context<Self>) {
        self.save_comic_place(cx);
        self.drop_comic();
    }

    fn drop_comic(&mut self) {
        if let Some(mut comic) = self.comic.take() {
            self.close_all_popups();
            self.comic_full_screen |= comic.full_screen;
            if comic.is_website() {
                let _ = std::fs::remove_dir_all(&comic.comic.location);
            }
            for drawn in std::mem::take(&mut comic.drawn).into_values() {
                self.comic_retired.extend(drawn.tiles);
            }
        }
    }

    /// Back to the shelf, which shows the new place.
    pub fn exit_comic(&mut self, cx: &mut Context<Self>) {
        let save = self.comic_place();
        self.drop_comic();
        self.reload_comics(save.map(|s| Box::new(s) as _), cx);
        cx.notify();
    }

    fn save_comic_place(&self, cx: &mut Context<Self>) {
        if let Some(save) = self.comic_place() {
            cx.background_executor()
                .spawn(async move { save() })
                .detach();
        }
    }

    /// Saves where the comic is, when called.
    pub fn comic_place(&self) -> Option<impl FnOnce() + Send + 'static> {
        let c = self.comic.as_ref().filter(|c| !c.is_website())?;
        let (id, (page, offset), end) = (c.comic.id.clone(), c.place(), c.at_end());
        Some(move || {
            let saved = shelf().store().and_then(|s| {
                s.set_place(&id, page, offset)?;
                if end {
                    s.set_finished(&id, true)
                } else {
                    Ok(())
                }
            });
            if let Err(e) = saved {
                eprintln!("the place in a comic was not saved: {e}");
            }
        })
    }

    fn comic_news(&mut self, news: impl Iterator<Item = Msg>, cx: &mut Context<Self>) {
        let mut asked_download = false;
        let mut found_lang = None;
        {
            let Some(c) = self.comic.as_mut() else {
                return;
            };
            let retired = &mut self.comic_retired;
            for msg in news {
                match msg {
                    Msg::Size(page, size) => {
                        if c.sizes[page] != Some(size) {
                            c.sizes[page] = Some(size);
                            c.arrange();
                        }
                    }
                    Msg::Sizes(sizes) => {
                        for (known, found) in c.sizes.iter_mut().zip(sizes) {
                            *known = known.or(found);
                        }
                        c.arrange();
                    }
                    Msg::Picture(page, drawn) => {
                        if let Some(old) = c.drawn.insert(page, drawn) {
                            retired.extend(old.tiles);
                        }
                    }
                    Msg::Frames(page, found) => {
                        c.frames.insert(page, found);
                    }
                    Msg::Broken(page, why) => {
                        c.broken.insert(page, why);
                    }
                    Msg::Reading(page) => c.reading = Some(page),
                    Msg::Text(page, epoch, found) => {
                        c.reading = None;
                        if locked(&c.work.queue).ask.epoch != epoch {
                            continue;
                        }
                        match found {
                            Ok(bubbles) => {
                                c.problem = None;
                                let old = c.words.remove(&page).unwrap_or_default();
                                let same = *old.bubbles == bubbles;
                                c.words.insert(
                                    page,
                                    PageWords {
                                        bubbles: Arc::new(bubbles),
                                        marks: if same { old.marks } else { Arc::default() },
                                        marked: old.marked.filter(|_| same),
                                    },
                                );
                                if c.guessed {
                                    let texts = c.words.values().flat_map(|w| w.bubbles.iter());
                                    found_lang = language(texts.map(|b| b.bubble.text.as_str()));
                                }
                            }
                            Err(OcrError::Failed(why)) => {
                                c.words.insert(page, PageWords::default());
                                c.problem = Some(OcrError::Failed(why));
                            }
                            Err(e) => {
                                asked_download |= e == OcrError::NotInstalled;
                                c.problem = Some(e);
                            }
                        }
                    }
                }
            }
            c.request(retired);
        }
        if asked_download {
            // Read on as soon as the engine is there.
            self.comic_waits = true;
        }
        if let Some(lang) = found_lang {
            self.comic_is_in(lang, cx);
        }
        self.mark_comic_words(cx);
        cx.notify();
    }

    fn reread_comic(&mut self) {
        let choice = self.store.settings.comics_ocr;
        self.close_all_popups();
        if let Some(c) = self.comic.as_mut() {
            c.read_again(ocr::engine_for(choice, c.lang));
        }
    }

    /// After a download, or another engine was chosen.
    pub fn comic_engine_changed(&mut self) {
        let choice = self.store.settings.comics_ocr;
        self.web_engine_changed();
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        let engine = ocr::engine_for(choice, c.lang);
        let changed = locked(&c.work.queue).ask.engine != engine;
        if changed || std::mem::take(&mut self.comic_waits) {
            self.reread_comic();
        }
    }

    /// What the colours of words in pictures depend on.
    pub fn mark_key(&self, lang: Lang) -> MarkKey {
        let mode = match (
            self.store.settings.comics_reader.words,
            self.reader_word_highlights,
        ) {
            (false, _) => WordHighlightMode::Off,
            (true, WordHighlightMode::Off) => WordHighlightMode::UnknownOnly,
            (true, mode) => mode,
        };
        let known = self.knowledge_of(lang);
        MarkKey {
            rev: word_mark_cache_rev(),
            known: known.map_or((0, 0), |k| (Arc::as_ptr(k) as usize, k.words.len())),
            mode,
            forms: self.store.known.match_word_forms,
            mask: self.reader_prefs.highlight_statuses,
        }
    }

    /// Colours the words of pages whose marks are missing or old.
    pub fn mark_comic_words(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.comic.as_ref() else {
            return;
        };
        let lang = c.lang;
        let key = self.mark_key(lang);
        if !c
            .words
            .values()
            .any(|w| w.marked != Some(key) && !w.bubbles.is_empty())
        {
            return;
        }
        let known = self
            .knowledge_of(lang)
            .cloned()
            .unwrap_or_else(|| Arc::new(Knowledge::empty(lang.is_zh())));
        let names = self.reader_names(lang);
        let cutter = c.cutter.as_ref().filter(|k| k.0 == names.len());
        let cutter = cutter.map(|k| k.1.clone());
        let stale: Vec<(usize, Marking)> = c
            .words
            .iter()
            .filter(|(_, w)| w.marked != Some(key) && !w.bubbles.is_empty())
            .map(|(&page, w)| {
                let marking = Marking {
                    bubbles: Arc::clone(&w.bubbles),
                    lang,
                    known: known.clone(),
                    names: names.clone(),
                    key,
                    cutter: cutter.clone(),
                    segmenter: self.store.settings.segmenter_kind(),
                };
                (page, marking)
            })
            .collect();
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        for (page, marking) in stale {
            if let Some(w) = c.words.get_mut(&page) {
                w.marked = Some(key);
            }
            let (bubbles, names) = (Arc::clone(&marking.bubbles), names.len());
            cx.spawn(async move |this, cx| {
                let task = cx.background_executor().spawn(async move { marking.run() });
                let (marks, cutter) = task.await;
                let _ = this.update(cx, |app, cx| {
                    let Some(c) = app.comic.as_mut() else {
                        return;
                    };
                    if let Some(w) = c.words.get_mut(&page)
                        && Arc::ptr_eq(&w.bubbles, &bubbles)
                        && w.marked == Some(key)
                    {
                        w.marks = marks;
                        if let Some(cutter) = cutter {
                            c.cutter.get_or_insert((names, cutter));
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        if c.cutter.as_ref().is_some_and(|k| k.0 != names.len()) {
            c.cutter = None;
        }
    }

    /// The word cutter for lookups in the comic.
    pub fn comic_cutter(&self) -> Option<Arc<ChineseCutter>> {
        self.comic_shown()?.cutter.as_ref().map(|c| c.1.clone())
    }

    /// Called before every drawing: the area may have changed.
    pub fn prepare_comic(&mut self, area: Bounds<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let retired = &mut self.comic_retired;
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        let reduce = self.reduce_motion;
        let screen = window.scale_factor();
        let mut changed = false;
        if c.area != area || c.screen != screen {
            c.area = area;
            c.screen = screen;
            if let Some(view) = c.view {
                let (whole, ..) = c.group(c.group_now());
                c.view = Some(view.settled(whole, c.area_size()));
            }
            if c.is_strip() {
                c.scroll(0.0);
            }
            if c.near.is_some() {
                c.aim_again();
            }
            changed = true;
        }
        if c.flown(reduce) {
            changed = true;
        }
        if c.flight.is_some() {
            window.request_animation_frame();
        }
        if c.turn.as_ref().is_some_and(|t| t.started.elapsed() >= TURN) {
            c.turn = None;
            changed = true;
        }
        let gliding = c.is_strip() && c.glide();
        if gliding || c.turn.is_some() {
            window.request_animation_frame();
        }
        if changed || gliding {
            c.request(retired);
        }
        self.mark_comic_words(cx);
    }

    // ----- what the user does

    /// After every move: other pages are needed, and the place is new.
    fn comic_moved(&mut self, cx: &mut Context<Self>) {
        self.close_all_popups();
        let retired = &mut self.comic_retired;
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        c.request(retired);
        c.selected = c.selected.filter(|(page, _)| c.shown().contains(page));
        c.place_seq += 1;
        let (id, seq) = (c.comic.id.clone(), c.place_seq);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(800))
                .await;
            let _ = this.update(cx, |app, cx| {
                let now = app.comic.as_ref();
                if now.is_some_and(|c| c.comic.id == id && c.place_seq == seq) {
                    app.save_comic_place(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn comic_go(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some(c) = self.comic.as_mut() {
            c.turn = None;
            c.go(page, 0.0);
            self.comic_moved(cx);
        }
    }

    /// The next pages, or the ones before. In a strip most of a screen.
    pub fn comic_step(&mut self, back: bool, cx: &mut Context<Self>) {
        let reduce = self.reduce_motion;
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        if c.is_strip() {
            let by = c.area_size().1 * if back { -0.85 } else { 0.85 };
            if reduce {
                c.scroll(by);
            } else {
                c.glide += by;
                c.glided = Instant::now();
            }
            self.comic_moved(cx);
            return;
        }
        let from = c.group_now();
        let to = if back {
            from.checked_sub(1)
        } else {
            Some(from + 1).filter(|&g| g < c.groups.len())
        };
        let Some(to) = to else {
            // The end offers the next volume.
            self.show_comic_bars(cx);
            return;
        };
        c.turn = (!reduce).then(|| Turn {
            from,
            from_right: back == c.rtl(),
            started: Instant::now(),
        });
        let page = c.groups[to].start;
        c.go(page, 0.0);
        self.comic_moved(cx);
    }

    /// Turns towards a side of the screen.
    pub fn comic_side(&mut self, right: bool, cx: &mut Context<Self>) {
        let rtl = self.comic.as_ref().is_some_and(|c| c.rtl());
        self.comic_step(right == rtl, cx);
    }

    /// Space: down the page first, then to the next one.
    fn comic_on(&mut self, back: bool, cx: &mut Context<Self>) {
        if let Some(c) = self.comic.as_mut()
            && !c.is_strip()
        {
            let by = c.area_size().1 * if back { 0.85 } else { -0.85 };
            if c.pan(0.0, by) {
                self.comic_moved(cx);
                return;
            }
        }
        self.comic_step(back, cx);
    }

    pub fn comic_pan(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        if let Some(c) = self.comic.as_mut() {
            c.pan(dx, dy);
            c.quiet();
            self.comic_moved(cx);
        }
    }

    pub fn comic_wheel(&mut self, ev: &gpui::ScrollWheelEvent, cx: &mut Context<Self>) {
        let reduce = self.reduce_motion;
        let precise = ev.delta.precise();
        let delta = ev.delta.pixel_delta(px(NOTCH_LINE));
        let (mut dx, mut dy) = (f32::from(delta.x), f32::from(delta.y));
        if ev.modifiers.control || ev.modifiers.platform {
            self.comic_zoom((dy * 0.002).exp(), Some(ev.position), cx);
            return;
        }
        if ev.modifiers.shift && dx == 0.0 {
            (dx, dy) = (dy, 0.0);
        }
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        if c.is_strip() {
            if precise || reduce {
                c.pan(dx, dy);
            } else {
                if dx != 0.0 {
                    c.pan(dx, 0.0);
                }
                if c.glide == 0.0 {
                    c.glided = Instant::now();
                }
                c.glide -= dy;
            }
            c.quiet();
            self.comic_moved(cx);
            return;
        }
        if c.turn.is_some() {
            return;
        }
        if c.pan(dx, dy) {
            c.push = 0.0;
            self.comic_moved(cx);
            return;
        }
        // Nothing left to scroll: the wheel turns the page. After a scroll it
        // takes one notch more, not to turn by accident.
        let (whole, _, start) = c.group(c.group_now());
        let scrolls = whole.1 * c.view.unwrap_or(start).scale > c.area_size().1 + 1.0;
        if c.push * dy < 0.0 {
            c.push = 0.0;
        }
        c.push += dy;
        if c.push.abs() >= if scrolls { 220.0 } else { 100.0 } {
            let back = c.push > 0.0;
            c.push = 0.0;
            self.comic_step(back, cx);
        }
    }

    /// Zooms by a factor around a point of the window, or the middle.
    pub fn comic_zoom(&mut self, by: f32, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        let (w, h) = c.area_size();
        let at = at.map_or((w / 2.0, h / 2.0), |at| {
            (
                f32::from(at.x - c.area.origin.x),
                f32::from(at.y - c.area.origin.y),
            )
        });
        c.zoom_to(c.zoom * by, at);
        self.comic_zoomed(cx);
    }

    fn comic_zoomed(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        c.quiet();
        let at = c.zoomed_at;
        if c.is_strip() && c.near.is_none() {
            self.store.settings.comics_reader.strip_zoom = c.zoom;
        }
        self.comic_moved(cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(SETTLED + Duration::from_millis(5))
                .await;
            let _ = this.update(cx, |app, _| {
                let retired = &mut app.comic_retired;
                if let Some(c) = app.comic.as_mut().filter(|c| c.zoomed_at == at) {
                    c.request(retired);
                    let _ = app.store.settings.save();
                }
            });
        })
        .detach();
    }

    pub fn comic_unzoom(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.comic.as_mut() {
            c.leave_panel();
            if c.is_strip() {
                let (w, h) = c.area_size();
                c.zoom_to(1.0, (w / 2.0, h / 2.0));
            } else {
                c.zoom = 1.0;
                c.view = None;
                c.zoomed_at = Instant::now();
            }
            self.comic_zoomed(cx);
        }
    }

    pub fn set_comic_fit(&mut self, fit: Fit, cx: &mut Context<Self>) {
        self.store.settings.comics_reader.fit = fit.tag().to_owned();
        if let Some(c) = self.comic.as_mut() {
            c.fit = fit;
        }
        self.comic_unzoom(cx);
    }

    /// Pages, direction and pairs, kept with the comic.
    pub fn change_comic(&mut self, change: impl FnOnce(&mut Comic), cx: &mut Context<Self>) {
        let kept = self.store.settings.comics_reader.strip_zoom;
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        c.leave_panel();
        let (was_strip, was) = (c.is_strip(), direction(&c.comic));
        change(&mut c.comic);
        if was_strip != c.is_strip() {
            c.zoom = if c.is_strip() { kept } else { 1.0 };
        }
        c.turn = None;
        c.arrange();
        let page = c.page;
        c.go(page, 0.0);
        let turned = was != direction(&c.comic);
        if turned {
            self.reread_comic();
        }
        self.comic_moved(cx);
        self.save_comic(cx);
    }

    fn save_comic(&self, cx: &mut Context<Self>) {
        let Some(comic) = self.comic.as_ref().map(|c| c.comic.clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move { shelf().store()?.set_details(&comic) })
                .await;
            if let Err(e) = saved {
                let _ = this.update(cx, |app, cx| app.push_toast(e, cx));
            }
        })
        .detach();
    }

    pub fn set_comic_direction(&mut self, right_to_left: bool, cx: &mut Context<Self>) {
        if let Some(c) = self.comic.as_mut() {
            c.direction_chosen = true;
        }
        self.change_comic(|c| c.right_to_left = right_to_left, cx);
    }

    pub fn set_comic_lang(&mut self, lang: Lang, cx: &mut Context<Self>) {
        self.store.settings.comics_reader.lang = Some(lang.tag().to_owned());
        let _ = self.store.settings.save();
        if let Some(c) = self.comic.as_mut() {
            c.menu = None;
            self.comic_is_in(lang, cx);
        }
    }

    /// The comic's language, from the user or its first text. One that turns
    /// out to be Japanese goes from right to left, unless the user chose.
    fn comic_is_in(&mut self, lang: Lang, cx: &mut Context<Self>) {
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        c.guessed = false;
        let turns = lang == Lang::Ja
            && c.comic.lang.is_none()
            && !c.comic.right_to_left
            && !c.direction_chosen;
        c.comic.lang = Some(lang.tag().to_owned());
        if c.lang != lang {
            c.lang = lang;
            c.cutter = None;
            self.reread_comic();
        }
        if turns {
            self.change_comic(|c| c.right_to_left = true, cx);
        } else {
            self.save_comic(cx);
        }
    }

    pub fn toggle_comic_words(&mut self, cx: &mut Context<Self>) {
        let words = &mut self.store.settings.comics_reader.words;
        *words = !*words;
        let _ = self.store.settings.save();
        self.mark_comic_words(cx);
        cx.notify();
    }

    pub fn toggle_comic_panel(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.comic.as_mut() {
            c.panel = !c.panel;
            c.selected = None;
            c.editing = None;
            c.menu = None;
            self.close_all_popups();
            self.show_comic_bars(cx);
        }
    }

    pub fn toggle_comic_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        self.close_all_popups();
        if let Some(c) = self.comic.as_mut() {
            c.menu = (c.menu != Some(menu)).then_some(menu);
            self.show_comic_bars(cx);
        }
    }

    pub fn toggle_comic_full_screen(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(c) = self.comic.as_mut() {
            c.full_screen = !window.is_fullscreen();
            window.toggle_fullscreen();
            cx.notify();
        }
    }

    /// Shows the bars and lets them go after a while.
    pub fn show_comic_bars(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        if !c.bars {
            c.bars = true;
            c.bars_changed = Instant::now();
        }
        c.bars_seq += 1;
        let seq = c.bars_seq;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BARS).await;
            let _ = this.update(cx, |app, cx| {
                if let Some(c) = app.comic.as_mut()
                    && c.bars_seq == seq
                    && !c.over_bars
                    && !c.sliding
                    && c.menu.is_none()
                    && !c.panel
                    && app.active_modal.is_none()
                {
                    c.bars = false;
                    c.bars_changed = Instant::now();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn toggle_comic_bars(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        if c.bars && !c.panel {
            c.bars = false;
            c.bars_changed = Instant::now();
            c.bars_seq += 1;
            cx.notify();
        } else {
            self.show_comic_bars(cx);
        }
    }

    /// Pointer moves anywhere in the window.
    pub fn comic_pointer(&mut self, at: Point<Pixels>, bar: f32, cx: &mut Context<Self>) {
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        let (y, end) = (f32::from(at.y), f32::from(c.area.bottom()));
        let near = |room: f32| y <= room || y >= end - room;
        let over = near(if c.bars { bar } else { 24.0 });
        if over != c.over_bars {
            c.over_bars = over;
            self.show_comic_bars(cx);
        }
    }

    /// A click on the pages: a word, a panel, or beside them a side or the
    /// middle.
    pub fn comic_click(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.comic_lookup(at, true, cx) || self.comic_from_panel(cx) {
            return;
        }
        let retired = &mut self.comic_retired;
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        if let Some(part) = c.part_at(at)
            && c.approach(part, retired)
        {
            cx.notify();
            return;
        }
        if c.frames_awaited(at) {
            return;
        }
        let across = (at.x - c.area.origin.x) / c.area.size.width.max(px(1.0));
        if c.is_strip() || (0.33..0.67).contains(&across) {
            self.toggle_comic_bars(cx);
        } else {
            self.comic_side(across > 0.5, cx);
        }
    }

    /// Zooms back out from a panel; `false` when it shows none.
    fn comic_from_panel(&mut self, cx: &mut Context<Self>) -> bool {
        let retired = &mut self.comic_retired;
        let Some(c) = self.comic.as_mut().filter(|c| c.near.is_some()) else {
            return false;
        };
        if c.flight.is_none() {
            c.withdraw(retired);
            cx.notify();
        }
        true
    }

    // ----- text

    /// Looks up the word at a point; `false` where there is none.
    pub fn comic_lookup(&mut self, at: Point<Pixels>, now: bool, cx: &mut Context<Self>) -> bool {
        let Some(c) = self.comic_shown() else {
            return false;
        };
        let Some((page, bubble, byte)) = c.text_at(at) else {
            return false;
        };
        let Some((corner, scale)) = c.on_screen(page) else {
            return false;
        };
        let found = &c.words[&page].bubbles[bubble].bubble;
        let text = found.text.clone();
        let anchor = LookupAnchor::boxes(Arc::new(found.clone()), corner, scale, c.area);
        self.note_pointer_on_text(at);
        let place = Bounds::new(at, size(px(1.0), px(1.0)));
        if now {
            self.trigger_reader_hover_lookup(page, bubble, 0, byte, &text, place, Some(anchor), cx);
        } else {
            self.schedule_or_trigger_reader_hover_lookup(
                page,
                bubble,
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

    /// The bubble a popup's word is from.
    pub fn comic_text(&self, page: usize, bubble: usize) -> Option<String> {
        let words = self.comic_shown()?.words.get(&page)?;
        Some(words.bubbles.get(bubble)?.bubble.text.clone())
    }

    /// Chooses a bubble in the panel and brings it onto the screen.
    pub fn select_comic_text(&mut self, page: usize, bubble: usize, cx: &mut Context<Self>) {
        self.close_all_popups();
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        if c.selected == Some((page, bubble)) {
            c.selected = None;
            cx.notify();
            return;
        }
        c.selected = Some((page, bubble));
        c.editing = None;
        let rect = c.words.get(&page).and_then(|w| w.bubbles.get(bubble));
        if let Some(rect) = rect.map(|b| b.bubble.rect)
            && let Some((corner, scale)) = c.on_screen(page)
        {
            let (w, h) = c.area_size();
            let x = f32::from(corner.x - c.area.origin.x) + (rect.x0 + rect.x1) / 2.0 * scale;
            let y = f32::from(corner.y - c.area.origin.y) + (rect.y0 + rect.y1) / 2.0 * scale;
            let inside = (w * 0.1..w * 0.9).contains(&x) && (h * 0.15..h * 0.85).contains(&y);
            if !inside {
                c.pan(w / 2.0 - x, h / 2.0 - y);
                self.comic_moved(cx);
            }
        }
        cx.notify();
    }

    pub fn edit_comic_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity().downgrade();
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        let Some((page, bubble)) = c.selected else {
            return;
        };
        let Some(b) = c.words.get(&page).and_then(|w| w.bubbles.get(bubble)) else {
            return;
        };
        let (key, text) = (b.key.clone(), b.bubble.text.clone());
        let (saved, left) = (app.clone(), app);
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", None, cx)
                .on_submit(move |text, _, cx| {
                    let text = text.to_owned();
                    let _ = saved.update(cx, |app, cx| app.correct_comic(Some(text), cx));
                })
                .on_cancel(move |window, cx| {
                    let _ = left.update(cx, |app, cx| {
                        if let Some(c) = app.comic.as_mut() {
                            c.editing = None;
                        }
                        app.focus_handle.focus(window);
                        cx.notify();
                    });
                });
            input.set_value(text);
            input
        });
        input.read(cx).focus(window);
        c.editing = Some(Editing { page, key, input });
        cx.notify();
    }

    /// Saves the text being edited, or with `None` the one that was read.
    pub fn correct_comic(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        self.close_all_popups();
        let Some(c) = self.comic.as_mut() else {
            return;
        };
        let (page, key) = match (c.editing.take(), c.selected) {
            (Some(e), _) => (e.page, e.key),
            (None, Some((page, bubble))) => {
                let Some(b) = c.words.get(&page).and_then(|w| w.bubbles.get(bubble)) else {
                    return;
                };
                (page, b.key.clone())
            }
            _ => return,
        };
        let text = text.map(|t| t.trim().to_owned());
        let (id, work) = (c.comic.id.clone(), Arc::clone(&c.work));
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move {
                    let store = shelf().store()?;
                    store.correct(&id, page as u32, &key, text.as_deref())?;
                    // Nothing is recognised again: that is in the cache.
                    work.change(|q| {
                        q.have.remove(&page);
                    });
                    Ok::<_, String>(())
                })
                .await;
            if let Err(e) = saved {
                let _ = this.update(cx, |app, cx| app.push_toast(e, cx));
            }
        })
        .detach();
        cx.notify();
    }

    pub fn copy_comic_text(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.comic.as_ref() else {
            return;
        };
        let texts: Vec<&str> = c
            .shown()
            .filter_map(|p| c.words.get(&p))
            .flat_map(|w| w.bubbles.iter().map(|b| b.bubble.text.as_str()))
            .collect();
        if !texts.is_empty() {
            let text = texts.join("\n");
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            self.push_toast("Copied the text on this page", cx);
        }
    }

    // ----- keys

    pub fn comic_key(
        &mut self,
        action: Option<&str>,
        key: &str,
        shift: bool,
        cmd: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            Some("prev-page") => return self.comic_side(false, cx),
            Some("next-page") => return self.comic_side(true, cx),
            Some("focus-mode") => return self.toggle_comic_full_screen(window, cx),
            Some("contents") => return self.toggle_comic_panel(cx),
            Some("mark-known") => return self.toggle_popup_word_known(cx),
            _ => {}
        }
        let strip = self.comic.as_ref().is_some_and(|c| c.is_strip());
        match key {
            "f11" => self.toggle_comic_full_screen(window, cx),
            "=" | "+" => self.comic_zoom(1.25, None, cx),
            "-" => self.comic_zoom(0.8, None, cx),
            "0" => self.comic_unzoom(cx),
            _ if cmd => {}
            "space" => self.comic_on(shift, cx),
            "pagedown" | "enter" => self.comic_step(false, cx),
            "pageup" | "backspace" => self.comic_step(true, cx),
            "down" | "up" => {
                let by = if key == "down" { -120.0 } else { 120.0 };
                if strip && !self.reduce_motion {
                    if let Some(c) = self.comic.as_mut() {
                        c.glided = Instant::now();
                        c.glide -= by;
                    }
                    self.comic_moved(cx);
                } else {
                    self.comic_pan(0.0, by, cx);
                }
            }
            "home" => self.comic_go(0, cx),
            "end" => self.comic_go(usize::MAX, cx),
            "u" => self.toggle_comic_words(cx),
            _ => {}
        }
    }

    pub fn comic_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let busy =
            |c: &ComicReader| c.editing.is_some() || c.menu.is_some() || c.selected.is_some();
        if !self.comic.as_ref().is_some_and(busy) && self.comic_from_panel(cx) {
            return;
        }
        let Some(c) = self.comic.as_mut() else {
            self.exit_comic(cx);
            return;
        };
        if c.editing.take().is_some() {
            self.focus_handle.focus(window);
        } else if c.menu.take().is_some() || c.selected.take().is_some() {
        } else if c.panel {
            self.toggle_comic_panel(cx);
        } else if c.full_screen && window.is_fullscreen() {
            self.toggle_comic_full_screen(window, cx);
        } else {
            self.exit_comic(cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(wants: &[(usize, Option<u32>, bool)]) -> Queue {
        Queue {
            stop: false,
            wants: wants
                .iter()
                .map(|&(page, width, shown)| Want { page, width, shown })
                .collect(),
            busy: HashSet::new(),
            broken: HashSet::new(),
            drawn: HashMap::new(),
            decoded: HashMap::new(),
            framed: HashSet::new(),
            measure: false,
            read: Vec::new(),
            have: HashSet::new(),
            quiet: Instant::now(),
            ask: Ask {
                lang: Lang::Zh,
                direction: Direction::LeftToRight,
                engine: ocr::Engine::PpOcr,
                epoch: 0,
            },
        }
    }

    #[test]
    fn pages_on_the_screen_come_first_and_get_sharp_before_others_begin() {
        let mut q = queue(&[(4, Some(800), true), (5, None, true), (6, Some(800), false)]);
        let next = |q: &Queue| {
            q.next().map(|(page, step)| match step {
                Step::Decode => (page, 0, false),
                Step::Draw(width, sharp) => (page, width, sharp),
            })
        };
        assert_eq!(next(&q), Some((4, 800, false)));
        q.busy.insert(4);
        assert_eq!(next(&q), Some((5, 0, false)));
        q.busy.clear();
        q.drawn.insert(4, (800, false));
        q.decoded.insert(5, Arc::new(RgbaImage::new(1, 1)));
        assert_eq!(next(&q), Some((4, 800, true)));
        q.drawn.insert(4, (800, true));
        assert_eq!(next(&q), Some((6, 800, true)));
        q.broken.insert(6);
        assert_eq!(next(&q), None);
        // Zoomed: the old picture stays until the new one is there.
        q.wants[0].width = Some(1200);
        assert_eq!(next(&q), Some((4, 1200, true)));
    }

    #[test]
    fn decoded_pages_stay_in_their_room() {
        let mut q = queue(&[(1, None, true), (2, None, false), (3, None, false)]);
        for page in [1, 2, 3, 9] {
            q.decoded.insert(page, Arc::new(RgbaImage::new(5000, 5000)));
        }
        q.shrink();
        let mut left: Vec<usize> = q.decoded.keys().copied().collect();
        left.sort_unstable();
        assert_eq!(left, [1, 2]);
    }
}
