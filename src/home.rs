//! Home: the start page. The book being read, large, with the way back into
//! it; the other books read lately; today's reading against the goal; this
//! month's reading as a calendar; and the totals. With an empty Library, a
//! welcome page with a place to drop books instead.
//!
//! Its figures are the reader's ([`crate::reading_stats`]). How far through
//! each book the reader is (from the chapter lengths saved by
//! [`crate::chapter_lengths`]), and the large covers, are worked out on a
//! background thread the first time Home shows a book.

use crate::icons::{
    self, ARROW_COUNTER_CLOCKWISE, BOOK_OPEN, BOOKS, CARDS, CARET_RIGHT, CHECK, CHECK_CIRCLE,
    CONFETTI, DOTS_THREE, EYE_SLASH, FIRE, FOLDER_OPEN, LIST_CHECKS, PLAY, TRASH,
};
use crate::library_reading::{both_days, calendar_shades, day_hover_split, day_level};
use crate::reader::{self, stats_mins as mins};
use crate::reading_stats::{self as rs, LeftAt, Summary};
use crate::{App, HistTab, charts, drop_works, fmt_int, palette, progress_percent as percent};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense,
    Shadow, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder, Vec2, pos2, vec2,
};
use hanstat::extract::{self, EncodingChoice};
use hanstat::history;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// The page's widest column (points): wider windows get margins.
const MAX_W: f32 = 1120.0;
/// Below this column width, side-by-side parts stack.
const WIDE: f32 = 900.0;
/// Space between the page's sections.
const SECTION: f32 = 40.0;
/// Covers keep a paperback's proportions (about 1 : 1.42) and are cut to fit.
const HERO_COVER: Vec2 = vec2(184.0, 262.0);
const SHELF_COVER: Vec2 = vec2(120.0, 171.0);
const SHELF_GAP: f32 = 24.0;
const SHELF_MAX: usize = 8;
/// The Today column beside the hero.
const TODAY_W: f32 = 250.0;
const RING: f32 = 104.0;
/// The year calendar's width: cells of about 11 points.
const YEAR_W: f32 = 30.0 + 53.0 * 14.0;

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// What Home keeps between frames.
#[derive(Default)]
pub(crate) struct HomeView {
    /// Made again only when the stats or the day change.
    summary: Option<(u64, i32, Arc<Summary>, rs::TrackerSettings)>,
    /// By book id; `None` while its details are being worked out.
    books: HashMap<String, Option<BookInfo>>,
    rx: Option<Receiver<Found>>,
    /// Known words and characters, counted for the knowledge at this address.
    known: Option<(usize, u64, u64)>,
    /// The daily goal being edited (minutes, characters).
    goal_edit: Option<(u32, u64)>,
    /// The "Reset reading data" confirmation window, for one book.
    reset_confirm: Option<ResetConfirm>,
}

/// Book details kept while confirming "Reset reading data".
#[derive(Clone)]
struct ResetConfirm {
    id: String,
    title: String,
    read_secs: f64,
    read_chars: u64,
    listen_secs: f64,
    finished: bool,
}

/// A book's details for Home.
struct BookInfo {
    /// Characters in each chapter, as the reader counts them (its places
    /// are offsets in these); `None`: not an EPUB the reader can open.
    chapters: Option<Arc<[usize]>>,
    /// The table of contents: spine index and label, in its order.
    toc: Vec<(usize, String)>,
    /// The large cover; `None`: there is none (the small one stands in).
    cover: Option<TextureHandle>,
}

/// A book's details, from the background thread.
struct Found {
    id: String,
    chapters: Option<Arc<[usize]>>,
    toc: Vec<(usize, String)>,
    cover: Option<egui::ColorImage>,
}

/// A book to ask the background thread about.
struct Ask {
    id: String,
    path: PathBuf,
    readable: bool,
}

/// A book shown on Home.
struct Shown {
    id: String,
    title: String,
    path: PathBuf,
    readable: bool,
    traditional: bool,
    /// A Korean book (its counts are Hangul syllables).
    korean: bool,
    /// Its Chinese characters; a Korean book's Hangul syllables as the
    /// reader counted them (0 until it has).
    han_total: u64,
    /// Where the reader left it; `None`: never opened in the reader.
    at: Option<LeftAt>,
    finished: bool,
    /// Whether the book has any reading stats (time, characters, or finished).
    has_stats: bool,
    /// Whether the book is marked read in Known words.
    marked_read: bool,
}

/// What a click on Home asks for, done once the page is drawn.
enum Act {
    Read(usize),
    Overview(usize),
    MarkRead(usize),
    RemoveRecent(usize),
    ResetReading(usize),
    Delete(usize),
    Library(HistTab),
    ReadingHistory,
    Activity,
    Open,
    Anki,
    Known,
    Goal(u32, u64),
}

impl HomeView {
    fn summary(&mut self) -> (Arc<Summary>, rs::TrackerSettings) {
        let now = rs::now();
        let rev = rs::revision();
        let today = rs::with(|s| rs::local_day(now, s.settings.day_start_hour));
        if let Some((r, t, s, set)) = &self.summary
            && *r == rev
            && *t == today
        {
            return (s.clone(), set.clone());
        }
        let (sum, set) = rs::with(|s| (Arc::new(s.summary(today)), s.settings.clone()));
        self.summary = Some((rev, today, sum.clone(), set.clone()));
        (sum, set)
    }

    /// Take in what the background thread found.
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.rx else { return };
        loop {
            match rx.try_recv() {
                Ok(f) => {
                    let cover = f.cover.map(|img| {
                        ctx.load_texture(
                            format!("home cover {}", f.id),
                            img,
                            egui::TextureOptions {
                                mipmap_mode: Some(egui::TextureFilter::Linear),
                                ..egui::TextureOptions::LINEAR
                            },
                        )
                    });
                    self.books.insert(
                        f.id,
                        Some(BookInfo {
                            chapters: f.chapters,
                            toc: f.toc,
                            cover,
                        }),
                    );
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.rx = None;
                    // Books still waiting were not found: asked again later.
                    self.books.retain(|_, b| b.is_some());
                    break;
                }
            }
        }
    }

    /// Work out the details of the books in `ask` not known yet, in order,
    /// one thread at a time.
    fn request(&mut self, ask: Vec<Ask>, ctx: &egui::Context) {
        if self.rx.is_some() {
            return;
        }
        let ask: Vec<Ask> = ask
            .into_iter()
            .filter(|a| !self.books.contains_key(&a.id))
            .collect();
        if ask.is_empty() {
            return;
        }
        for a in &ask {
            self.books.insert(a.id.clone(), None);
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for a in ask {
                if tx.send(find(a)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        self.rx = Some(rx);
    }

    /// Forget a book's details (its file was replaced or it was removed).
    pub(crate) fn forget(&mut self, id: &str) {
        self.books.remove(id);
    }
}

/// A book's chapter lengths and contents, and its large cover (made from
/// the book the first time: books analysed before Home have only the small
/// one).
fn find(a: Ask) -> Found {
    let (mut chapters, mut toc) = (None, Vec::new());
    if a.readable
        && let Ok(epub) = reader::epub::Epub::open(&a.path)
    {
        chapters = Some(crate::chapter_lengths::of_open(&a.id, &epub));
        toc = epub
            .toc
            .iter()
            .map(|t| (t.spine, t.label.trim().to_owned()))
            .filter(|(_, l)| !l.is_empty())
            .collect();
    }
    let large = history::large_cover_path(&a.id);
    // Only books with a small cover have one to find.
    if a.readable
        && !large.is_file()
        && history::cover_path(&a.id).is_file()
        && let Ok(book) = extract::load(&a.path, EncodingChoice::Auto)
        && let Some(c) = &book.cover
    {
        let _ = history::save_large_cover(c, &large);
    }
    let cover = image::open(&large).ok().map(|img| {
        let img = img.into_rgba8();
        egui::ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        )
    });
    Found {
        id: a.id,
        chapters,
        toc,
        cover,
    }
}

/// The contents entry the chapter at `spine` comes under: the last entry
/// at or before it.
fn chapter_name(toc: &[(usize, String)], spine: usize) -> Option<&str> {
    let best = toc.iter().map(|t| t.0).filter(|&s| s <= spine).max()?;
    toc.iter().find(|t| t.0 == best).map(|t| t.1.as_str())
}

/// "about 4 h 10 min left" for the rest of a book of `han` characters at
/// `cpm` characters a minute; `None` when there is nothing to go on.
fn time_left(han: u64, done: f32, cpm: f32) -> Option<String> {
    if han == 0 || cpm <= 0.0 {
        return None;
    }
    let m = (han as f64 * (1.0 - done as f64).max(0.0) / cpm as f64).round() as u64;
    Some(if m < 1 {
        "less than a minute left".to_owned()
    } else if m < 60 {
        format!("about {m} min left")
    } else {
        // To five minutes: the speed is no closer than that.
        let m = (m + 2) / 5 * 5;
        match m % 60 {
            0 => format!("about {} h left", m / 60),
            r => format!("about {} h {r} min left", m / 60),
        }
    })
}

/// "today", "yesterday", "3 days ago".
fn ago(day: i32, today: i32) -> String {
    match today - day {
        ..=0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        n => format!("{n} days ago"),
    }
}

/// Short [`ago`], for under the shelf's covers.
fn ago_short(day: i32, today: i32) -> String {
    match today - day {
        ..=0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        n if n < 7 => format!("{n} d ago"),
        n if n < 60 => format!("{} wk ago", n / 7),
        n => format!("{} mo ago", n / 30),
    }
}

/// "Good morning" and the like, by the hour.
fn greeting(hour: i64) -> &'static str {
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

/// How many shelf covers fit in `w`.
fn shelf_fits(w: f32) -> usize {
    (((w + SHELF_GAP) / (SHELF_COVER.x + SHELF_GAP)).floor() as usize).max(1)
}

/// The accent a coverless book's tile takes: the same for the same book.
fn tile_accent(id: &str) -> Color32 {
    let c = palette::cat();
    let accents = [
        c.mauve, c.blue, c.teal, c.peach, c.pink, c.sapphire, c.green, c.lavender, c.flamingo,
    ];
    let h = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    });
    accents[(h % accents.len() as u64) as usize]
}

/// The part of a `size` image that fills a box of `aspect` (width ÷
/// height), centred: the rest is cut off.
fn cover_uv(size: Vec2, aspect: f32) -> Rect {
    let a = size.x / size.y.max(1.0);
    if a > aspect {
        let k = (1.0 - aspect / a) / 2.0;
        Rect::from_min_max(pos2(k, 0.0), pos2(1.0 - k, 1.0))
    } else {
        let k = (1.0 - a / aspect) / 2.0;
        Rect::from_min_max(pos2(0.0, k), pos2(1.0, 1.0 - k))
    }
}

/// A cover in `rect`, with a soft shadow that grows with `lift` (0..=1);
/// a tile with the title when there is no cover.
pub(crate) fn paint_cover(
    ui: &Ui,
    rect: Rect,
    tex: Option<&TextureHandle>,
    title: &str,
    id: &str,
    lift: f32,
) {
    let p = ui.painter();
    let dark = palette::dark();
    let radius = CornerRadius::same(8);
    let shadow = Shadow {
        offset: [0, (4.0 + 6.0 * lift) as i8],
        blur: (14.0 + 12.0 * lift) as u8,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 110 } else { 38 }),
    };
    p.add(shadow.as_shape(rect, radius));
    match tex {
        Some(t) => {
            let uv = cover_uv(t.size_vec2(), rect.width() / rect.height());
            egui::Image::from_texture(egui::load::SizedTexture::from_handle(t))
                .uv(uv)
                .corner_radius(radius)
                .paint_at(ui, rect);
        }
        None => {
            let c = palette::cat();
            let accent = tile_accent(id);
            p.rect_filled(rect, radius, palette::mix(accent, c.base, 0.28));
            let band = Rect::from_min_size(rect.min, vec2(rect.width(), 6.0));
            p.rect_filled(
                band,
                CornerRadius {
                    nw: 8,
                    ne: 8,
                    sw: 0,
                    se: 0,
                },
                accent,
            );
            let size = if rect.width() > 150.0 { 17.0 } else { 13.0 };
            let mut job = egui::text::LayoutJob::simple(
                title.to_owned(),
                palette::bold(size),
                c.text,
                rect.width() - 24.0,
            );
            job.wrap.max_rows = 6;
            job.wrap.break_anywhere = true;
            job.halign = Align::Center;
            let g = p.layout_job(job);
            p.galley(
                pos2(rect.center().x, rect.min.y + rect.height() * 0.3),
                g,
                c.text,
            );
        }
    }
    p.rect_stroke(
        rect,
        radius,
        Stroke::new(
            1.0,
            if dark {
                Color32::from_white_alpha(14)
            } else {
                Color32::from_black_alpha(22)
            },
        ),
        StrokeKind::Inside,
    );
}

/// A thin rounded bar `done` (0..=1) of the way.
pub(crate) fn progress_bar(ui: &Ui, rect: Rect, done: f32) {
    let c = palette::cat();
    let r = rect.height() / 2.0;
    ui.painter().rect_filled(rect, r, c.surface0);
    if done > 0.0 {
        let w = (rect.width() * done.clamp(0.0, 1.0)).max(rect.height());
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, vec2(w, rect.height())),
            r,
            c.mauve,
        );
    }
}

/// The ring's colour at `done` (0..=1): red at the start, through orange
/// (peach) and yellow, to green when the goal is met. Yellow sits between
/// peach and green because blending those two directly goes through khaki.
fn ring_colour(c: &palette::Flavour, done: f32) -> Color32 {
    let stops = [
        (0.0, c.red),
        (0.45, c.peach),
        (0.75, c.yellow),
        (1.0, c.green),
    ];
    let done = done.clamp(0.0, 1.0);
    for w in stops.windows(2) {
        let ((a, from), (b, to)) = (w[0], w[1]);
        if done <= b {
            return palette::mix(to, from, (done - a) / (b - a));
        }
    }
    c.green
}

/// A ring of `RING` points, `done` (0..=1) of it drawn round from the top.
fn ring(ui: &mut Ui, done: f32, middle: &str, under: &str, hover: &str) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(RING), Sense::hover());
    resp.on_hover_text(icons::rich(ui, hover));
    let p = ui.painter();
    let c = palette::cat();
    let width = 9.0;
    let r = RING / 2.0 - width / 2.0 - 1.0;
    let centre = rect.center();
    p.circle_stroke(centre, r, Stroke::new(width, c.surface0));
    let done = done.clamp(0.0, 1.0);
    if done > 0.0 {
        let n = (96.0 * done).ceil().max(2.0) as usize;
        let at = |i: usize| {
            let a =
                -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * done * i as f32 / n as f32;
            centre + r * vec2(a.cos(), a.sin())
        };
        let points: Vec<Pos2> = (0..=n).map(at).collect();
        let fill = ring_colour(c, done);
        // Round ends.
        p.circle_filled(points[0], width / 2.0, fill);
        p.circle_filled(points[n], width / 2.0, fill);
        p.add(egui::Shape::line(points, Stroke::new(width, fill)));
    }
    p.text(
        centre - vec2(0.0, 6.0) * palette::text_scale(ui.ctx()),
        Align2::CENTER_CENTER,
        middle,
        palette::bold(24.0),
        c.text,
    );
    p.text(
        centre + vec2(0.0, 15.0) * palette::text_scale(ui.ctx()),
        Align2::CENTER_CENTER,
        under,
        FontId::proportional(11.0),
        palette::weak(),
    );
}

/// A section's title, its count, and a link at the right.
fn section_head(
    ui: &mut Ui,
    title: &str,
    count: Option<usize>,
    link: Option<(&str, &str)>,
) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.label(palette::bold_text(title, 19.0).color(palette::strong()));
        if let Some(n) = count {
            ui.label(
                RichText::new(fmt_int(n as u64))
                    .size(15.0)
                    .color(palette::weak()),
            );
        }
        if let Some((l, hover)) = link {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                clicked = ui
                    .add(
                        egui::Button::new(icons::rich(ui, RichText::new(l).color(palette::weak())))
                            .frame(false),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(hover)
                    .clicked();
            });
        }
    });
    clicked
}

/// The page's column: at most [`MAX_W`] wide, centred.
fn column(ui: &mut Ui, max: f32, add: impl FnOnce(&mut Ui, f32)) {
    let avail = ui.available_width();
    let w = avail.min(max);
    let pad = ((avail - w) / 2.0).floor();
    let spacing = ui.spacing().item_spacing;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = spacing;
            ui.set_width(w);
            add(ui, w);
        });
    });
}

/// The primary button: filled with the accent.
pub(crate) fn primary(ui: &mut Ui, text: &str) -> egui::Response {
    filled(
        ui,
        RichText::new(text).size(15.0),
        Some((vec2(18.0, 9.0), 10)),
    )
}

/// [`primary`] at the size of an ordinary button, for a row of them.
pub(crate) fn primary_compact(ui: &mut Ui, text: &str) -> egui::Response {
    filled(ui, RichText::new(text), None)
}

/// The mauve of a [`filled`] button when idle, hovered and pressed: hover and
/// press lean towards the text colour, so lighter on dark, darker on light.
fn filled_fills() -> [Color32; 3] {
    let c = palette::cat();
    [
        c.mauve,
        palette::mix(c.text, c.mauve, 0.18),
        palette::mix(c.text, c.mauve, 0.32),
    ]
}

/// A mauve button that keeps its size in every state. egui's button style
/// pays for the hover/press outline by shrinking the padding, so overriding
/// the stroke on the button alone made it lose 2 px on hover; clearing the
/// outline in the style keeps the padding constant instead. The fill is set
/// per state in the style too (not with `Button::fill`, which would pin it),
/// so hovering highlights the button like the others.
fn filled(ui: &mut Ui, text: RichText, size: Option<(egui::Vec2, u8)>) -> egui::Response {
    let c = palette::cat();
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for (v, fill) in [&mut w.inactive, &mut w.hovered, &mut w.active]
            .into_iter()
            .zip(filled_fills())
        {
            v.bg_stroke = Stroke::NONE;
            v.expansion = 0.0;
            v.weak_bg_fill = fill;
            v.bg_fill = fill;
        }
        let text = text.color(c.crust);
        match size {
            Some((padding, radius)) => {
                ui.spacing_mut().button_padding = padding;
                centred_button(ui, icons::rich_filled(ui, text), radius)
            }
            None => ui.add(egui::Button::new(icons::rich(ui, text))),
        }
    })
    .inner
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A quieter button beside [`primary`].
fn secondary(ui: &mut Ui, text: &str) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(16.0, 9.0);
        let job = icons::rich(ui, RichText::new(text).size(15.0));
        centred_button(ui, job, 10)
    })
    .inner
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Centre the capital height and the leading icon in the button. Measuring
/// "H" keeps the baseline stable across labels with different descenders.
/// egui sizes the button with a transparent label, then we paint over it.
fn centred_button(ui: &mut Ui, job: egui::text::LayoutJob, radius: u8) -> egui::Response {
    let section =
        |s: &egui::text::LayoutSection| &job.text[s.byte_range.start.0..s.byte_range.end.0];
    let n_icon = job
        .sections
        .iter()
        .take_while(|s| section(s).chars().all(icons::is_icon))
        .count();
    let mut icon = egui::text::LayoutJob::default();
    let mut rest = egui::text::LayoutJob::default();
    let mut hidden = job.clone();
    for (i, s) in job.sections.iter().enumerate() {
        let to = if i < n_icon { &mut icon } else { &mut rest };
        to.append(section(s), s.leading_space, s.format.clone());
    }
    for s in &mut hidden.sections {
        s.format.color = Color32::TRANSPARENT;
    }
    let resp = ui.add(egui::Button::new(hidden).corner_radius(radius));
    let color = ui.style().interact(&resp).text_color();
    let painter = ui.painter();
    let ppp = ui.ctx().pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let rest_font = rest.sections.first().map(|s| s.format.font_id.clone());
    let icon = (!icon.text.is_empty()).then(|| painter.layout_job(icon));
    let rest = painter.layout_job(rest);
    let width = icon.as_ref().map_or(0.0, |g| g.size().x) + rest.size().x;
    let mut x = snap(resp.rect.center().x - width / 2.0);
    let mid = resp.rect.center().y;
    let line = rest_font.and_then(|font| {
        let cap = painter.layout_no_wrap("H".to_owned(), font, color);
        let height = -cap.rows.first()?.glyphs.first()?.uv_rect.offset.y;
        let first = rest.rows.first()?;
        let base = first.pos.y + first.glyphs.first()?.pos.y;
        Some(base - height / 2.0)
    });
    if let Some(g) = icon {
        let (top, bottom) = ink_rows(&g).unwrap_or((0.0, g.size().y));
        // Without text, the icon is centred in the button.
        let at = line.map_or(mid, |l| snap(mid - l) + l);
        let y = snap(at - (top + bottom) / 2.0);
        x += g.size().x;
        painter.galley(pos2(x - g.size().x, y), g, color);
    }
    let y = snap(mid - line.unwrap_or(rest.size().y / 2.0));
    painter.galley(pos2(x, y), rest, color);
    resp
}

/// The top and bottom of the ink in `galley`, from its top.
fn ink_rows(galley: &egui::Galley) -> Option<(f32, f32)> {
    galley
        .rows
        .iter()
        .flat_map(|r| {
            r.glyphs
                .iter()
                .filter(|g| !g.uv_rect.is_nothing())
                .map(move |g| {
                    let top = r.pos.y + g.pos.y + g.uv_rect.offset.y;
                    (top, top + g.uv_rect.size.y)
                })
        })
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

impl App {
    /// Home, in the central panel.
    pub(crate) fn home_page(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        self.home_view.poll(ctx);
        let mut act = None;
        if self.history.all().next().is_none() {
            egui::ScrollArea::vertical()
                .id_salt("home")
                .auto_shrink(false)
                .show(ui, |ui| welcome(ui, &mut act));
            self.home_act(act, ctx);
            return;
        }
        // Known words: the merged knowledge is made when a book is
        // compared; with none opened yet, made here once.
        if self.known.merged_from.is_none() {
            self.update_merged();
        }
        let known = self.home_known();
        let (sum, set) = self.home_view.summary();
        let books = self.home_books(&sum);
        let ask = books
            .iter()
            .take(1 + SHELF_MAX)
            .map(|b| Ask {
                id: b.id.clone(),
                path: b.path.clone(),
                readable: b.readable,
            })
            .collect();
        self.home_view.request(ask, ctx);
        // Small covers stand in until the large ones are loaded (decoded off the UI thread).
        for b in books.iter().take(1 + SHELF_MAX) {
            let _ = self
                .covers
                .get_or_request(ctx, &b.id, self.history.cover(&b.id));
        }
        let cpm = self.cpm();
        let ko_cpm = self.ko_cpm();
        let library_size = self.history.all().count();
        let view = &mut self.home_view;
        let covers = &self.covers;
        let cover_of = |id: &str| -> Option<&TextureHandle> {
            match view_cover(&view.books, id) {
                Some(t) => Some(t),
                None => covers.get(id),
            }
        };
        let books_info = &view.books;
        let progress = |b: &Shown| -> Option<f32> {
            if b.finished {
                return Some(1.0);
            }
            let at = b.at?;
            let info = books_info.get(&b.id)?.as_ref()?;
            Some(crate::chapter_lengths::through(info.chapters.as_ref()?, at))
        };
        let goal_edit = &mut view.goal_edit;
        egui::ScrollArea::vertical()
            .id_salt("home")
            .auto_shrink(false)
            .show(ui, |ui| {
                column(ui, MAX_W, |ui, w| {
                    ui.add_space(22.0);
                    header(ui, library_size, &mut act);
                    ui.add_space(30.0);
                    let wide = w >= WIDE;
                    if let Some(hero) = books.first() {
                        let info = books_info.get(&hero.id).and_then(|i| i.as_ref());
                        let today_w = if wide { palette::fit(ui, TODAY_W) } else { 0.0 };
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let r = hero_cover(ui, hero, cover_of(&hero.id), &mut act);
                            ui.add_space(36.0);
                            let text_w =
                                (w - r.width() - 36.0 - if wide { today_w + 40.0 } else { 0.0 })
                                    .max(160.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = vec2(8.0, 5.0);
                                ui.set_width(text_w);
                                hero_text(
                                    ui,
                                    hero,
                                    info,
                                    progress(hero),
                                    if hero.korean { ko_cpm } else { cpm },
                                    &sum,
                                    &set,
                                    &mut act,
                                );
                            });
                            if wide {
                                ui.add_space(40.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(8.0, 5.0);
                                    ui.set_width(today_w);
                                    today(ui, &sum, goal_edit, &mut act);
                                });
                            }
                        });
                        if !wide {
                            ui.add_space(SECTION);
                            today(ui, &sum, goal_edit, &mut act);
                        }
                    }
                    let shelf: Vec<&Shown> = books
                        .iter()
                        .skip(1)
                        .filter(|b| b.at.is_some())
                        .take(SHELF_MAX.min(shelf_fits(w)))
                        .collect();
                    if !shelf.is_empty() {
                        ui.add_space(SECTION);
                        let read = books.iter().skip(1).filter(|b| b.at.is_some()).count();
                        if section_head(
                            ui,
                            "Recently read",
                            Some(read),
                            Some((
                                &format!("See all {CARET_RIGHT}"),
                                "Show every book with reading stats",
                            )),
                        ) {
                            act = Some(Act::ReadingHistory);
                        }
                        ui.add_space(14.0);
                        shelf_row(
                            ui, &shelf, &books, &cover_of, &progress, &sum, &set, &mut act,
                        );
                    }
                    ui.add_space(SECTION);
                    year(ui, &sum, &mut act);
                    ui.add_space(SECTION);
                    totals(ui, &sum, &set, known, w);
                    ui.add_space(SECTION);
                });
            });
        self.home_act_books(act, &books, ctx);
        self.home_reset_window(ctx);
    }

    /// The books Home shows: those read in the reader (not hidden from
    /// recently read), the one moved in last first; or, with none, the book
    /// analysed last.
    fn home_books(&self, sum: &Summary) -> Vec<Shown> {
        let finished: HashSet<&str> = sum
            .books
            .iter()
            .filter(|(_, b)| b.finished.is_some())
            .map(|(id, _)| id.as_str())
            .collect();
        let has_stats: HashSet<&str> = sum.books.iter().map(|(id, _)| id.as_str()).collect();
        let shown = |e: &history::Entry, at: Option<LeftAt>| Shown {
            id: e.id.clone(),
            title: e.title.clone(),
            path: e.path.clone(),
            readable: reader::opens(&e.stats.format),
            traditional: e.stats.variant == "Traditional",
            korean: e.stats.language.is_korean(),
            han_total: if e.stats.language.is_korean() {
                rs::with(|s| s.books.get(&e.id).map_or(0, |b| b.han_total))
            } else {
                e.stats.han_total
            },
            at,
            finished: finished.contains(e.id.as_str()),
            has_stats: has_stats.contains(e.id.as_str()),
            marked_read: self.known.settings.read_book(&e.id).is_some(),
        };
        let places: Vec<(&history::Entry, LeftAt)> = rs::with(|s| {
            self.history
                .all()
                .filter(|e| reader::opens(&e.stats.format))
                .filter(|e| !s.hidden_recent.contains(&e.id))
                .filter_map(|e| s.places.get(&e.id).copied().map(|at| (e, at)))
                .collect()
        });
        let mut read: Vec<Shown> = places
            .into_iter()
            .map(|(e, at)| shown(e, Some(at)))
            .collect();
        read.sort_by_key(|b| std::cmp::Reverse(b.at.map_or(0, |a| a.saved)));
        if read.is_empty()
            && let Some(e) = self.history.all().max_by_key(|e| e.analysed)
        {
            read.push(shown(e, None));
        }
        read
    }

    /// Known words and characters (Anki and the lists), counted once for
    /// each new knowledge.
    pub(crate) fn goal_settings(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let goal = self.home_view.summary().0.goal;
        let mut act = None;
        ui.horizontal(|ui| {
            ui.strong("Daily goal");
            goal_menu(
                ui,
                goal.map(|g| (g.minutes, g.chars)),
                &mut self.home_view.goal_edit,
                &mut act,
            );
        });
        self.home_act(act, ctx);
    }

    fn home_known(&mut self) -> Option<(u64, u64)> {
        let k = self.known.merged.as_ref()?;
        let key = Arc::as_ptr(k) as usize;
        if let Some((at, w, c)) = self.home_view.known
            && at == key
        {
            return Some((w, c));
        }
        let w = k.words.values().filter(|s| s.is_known()).count() as u64;
        let c = k.chars.values().filter(|s| s.is_known()).count() as u64;
        self.home_view.known = Some((key, w, c));
        Some((w, c))
    }

    fn home_act_books(&mut self, act: Option<Act>, books: &[Shown], ctx: &egui::Context) {
        match act {
            Some(Act::Read(i)) => {
                let Some(b) = books.get(i) else { return };
                match reader::Reader::open(&b.path, Some(&b.id), b.traditional, ctx) {
                    Ok(r) => self.reader = Some(r),
                    Err(e) => self.set_error("reader", e),
                }
            }
            Some(Act::Overview(i)) => {
                let Some(b) = books.get(i) else { return };
                if self.report.is_some() && self.report_id.as_deref() == Some(b.id.as_str()) {
                    self.home = false;
                } else {
                    self.open(b.path.clone(), ctx);
                }
            }
            Some(Act::MarkRead(i)) => {
                let Some(b) = books.get(i) else { return };
                self.open_read_dialog(&b.id);
            }
            Some(Act::RemoveRecent(i)) => {
                let Some(b) = books.get(i) else { return };
                rs::hide_recent(&b.id);
                if let Err(e) = rs::save() {
                    self.set_error("reading stats", e);
                }
                let time = ctx.input(|inp| inp.time);
                self.toast = Some((
                    format!("Removed “{}” from recently read", b.title),
                    time + 4.0,
                ));
            }
            Some(Act::ResetReading(i)) => {
                let Some(b) = books.get(i) else { return };
                let (read_secs, read_chars, listen_secs, finished) = rs::with(|s| {
                    s.books.get(&b.id).map_or((0.0, 0, 0.0, false), |bs| {
                        let t = bs.totals();
                        (
                            t.read_secs,
                            t.read_chars,
                            t.listen_secs,
                            bs.finished.is_some(),
                        )
                    })
                });
                self.home_view.reset_confirm = Some(ResetConfirm {
                    id: b.id.clone(),
                    title: b.title.clone(),
                    read_secs,
                    read_chars,
                    listen_secs,
                    finished,
                });
            }
            Some(Act::Delete(i)) => {
                let Some(b) = books.get(i) else { return };
                self.remove_book(&b.id, ctx.input(|inp| inp.time));
            }
            other => self.home_act(other, ctx),
        }
    }

    fn home_reset_window(&mut self, ctx: &egui::Context) {
        let Some(target) = self.home_view.reset_confirm.clone() else {
            return;
        };
        let mut open = true;
        let mut close = false;
        let has_timed = target.read_secs >= 1.0
            || target.read_chars > 0
            || target.listen_secs >= 1.0
            || target.finished;
        let bounds = palette::popup_bounds(ctx);
        let max_inner = palette::popup_max_inner(ctx, bounds);
        palette::popup_window(ctx, "Reset reading data")
            .id(egui::Id::unique("home_reset_reading"))
            .collapsible(false)
            .open(&mut open)
            .default_width(420.0_f32.min(max_inner.x))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(bounds.center())
            .show(ctx, |ui| {
                if has_timed {
                    let mut parts = Vec::new();
                    if target.read_secs >= 1.0 || target.read_chars > 0 {
                        parts.push(format!(
                            "{} and {} characters read",
                            mins(target.read_secs),
                            fmt_int(target.read_chars)
                        ));
                    }
                    if target.listen_secs >= 1.0 {
                        parts.push(format!("{} listened", mins(target.listen_secs)));
                    }
                    let stats_note = if parts.is_empty() {
                        "its finished status".to_owned()
                    } else {
                        parts.join(", ")
                    };
                    ui.label(format!(
                        "Reset all reading data for “{}”? This removes {} and resets your saved page to the start. This can't be undone.",
                        target.title, stats_note
                    ));
                } else {
                    ui.label(format!(
                        "Reset reading progress for “{}”? Your saved page will be reset to the start and it will be taken off Recently read.",
                        target.title
                    ));
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("The book stays in your Library.")
                        .weak()
                        .small(),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("Reset").color(palette::error()))
                        .clicked()
                    {
                        rs::reset_book(&target.id);
                        if let Err(e) = rs::save() {
                            self.set_error("reading stats", e);
                        }
                        if let Err(e) = reader::forget_positions([target.id.as_str()]) {
                            self.set_error("reader position", e);
                        }
                        let time = ctx.input(|inp| inp.time);
                        self.toast = Some((
                            format!("Reset reading data for “{}”", target.title),
                            time + 4.0,
                        ));
                        close = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        if close || !open {
            self.home_view.reset_confirm = None;
        }
    }

    fn home_act(&mut self, act: Option<Act>, ctx: &egui::Context) {
        match act {
            Some(Act::Library(tab)) => {
                self.show_history = true;
                self.history_tab = tab;
            }
            Some(Act::Activity) => self.reading_activity(),
            Some(Act::ReadingHistory) => {
                self.reading_activity();
                self.reading_view.show_history();
            }
            Some(Act::Open) => self.open_dialog(ctx),
            Some(Act::Anki) => self.toggle_anki(ctx),
            Some(Act::Known) => self.open_vocabulary(crate::Vocabulary::Levels, ctx),
            Some(Act::Goal(minutes, chars)) => {
                let today = self.home_view.summary().0.today;
                rs::update_meta(|s| s.set_goal(today, minutes, chars));
                if let Err(e) = rs::save() {
                    self.set_error("reading stats", e);
                }
            }
            Some(
                Act::Read(_)
                | Act::Overview(_)
                | Act::MarkRead(_)
                | Act::RemoveRecent(_)
                | Act::ResetReading(_)
                | Act::Delete(_),
            )
            | None => {}
        }
    }
}

fn view_cover<'a>(
    books: &'a HashMap<String, Option<BookInfo>>,
    id: &str,
) -> Option<&'a TextureHandle> {
    books.get(id)?.as_ref()?.cover.as_ref()
}

/// "Good evening", the date, and the Library's size.
fn header(ui: &mut Ui, library_size: usize, act: &mut Option<Act>) {
    let now = rs::now();
    let local = now + rs::utc_offset(now as i64) as f64;
    let secs = local.floor() as i64;
    let day = secs.div_euclid(86_400);
    let hour = secs.rem_euclid(86_400) / 3600;
    let (_, m, d) = rs::civil(day);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(palette::bold_text(greeting(hour), 28.0).color(palette::strong()));
            ui.label(
                RichText::new(format!(
                    "{}, {d} {}",
                    WEEKDAYS[rs::weekday(day as i32) as usize],
                    MONTHS[m as usize - 1]
                ))
                .size(15.0)
                .color(palette::weak()),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let books = if library_size == 1 { "book" } else { "books" };
            if ui
                .add(
                    egui::Button::new(icons::rich(
                        ui,
                        RichText::new(format!(
                            "{BOOKS} {} {books} in your Library {CARET_RIGHT}",
                            fmt_int(library_size as u64)
                        ))
                        .color(palette::weak()),
                    ))
                    .frame(false),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                *act = Some(Act::Library(HistTab::Books));
            }
        });
    });
}

/// The `…` button at the top-right corner of a book cover, shown while the
/// cover is hovered or its menu is open. Returns whether the button itself
/// was clicked this frame.
#[allow(clippy::too_many_arguments)]
fn cover_menu_button(
    ui: &mut Ui,
    drawn: Rect,
    id: egui::Id,
    index: usize,
    b: &Shown,
    size: f32,
    inset: f32,
    show: bool,
    act: &mut Option<Act>,
) -> bool {
    let popup_id = id.with("menu");
    if !show {
        return false;
    }
    let btn_rect = Rect::from_min_size(
        pos2(drawn.max.x - inset - size, drawn.min.y + inset),
        Vec2::splat(size),
    );
    let btn = ui
        .interact(btn_rect, id.with("more"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let menu_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let c = palette::cat();
    let dark = palette::dark();
    let fill = if menu_open || btn.hovered() {
        c.surface1.gamma_multiply(0.96)
    } else {
        c.base.gamma_multiply(0.90)
    };
    let stroke = Stroke::new(
        1.0,
        if dark {
            Color32::from_white_alpha(28)
        } else {
            Color32::from_black_alpha(32)
        },
    );
    let radius = size / 2.0;
    ui.painter().rect_filled(btn_rect, radius, fill);
    ui.painter()
        .rect_stroke(btn_rect, radius, stroke, StrokeKind::Inside);
    icons::paint(
        ui.painter(),
        btn_rect.center(),
        DOTS_THREE,
        size * 0.62,
        true,
        c.text,
    );
    if !menu_open {
        btn.clone().on_hover_text("More options");
    }
    egui::Popup::menu(&btn).id(popup_id).show(|ui| {
        ui.set_min_width(200.0);
        if ui
            .button(icons::rich(ui, format!("{BOOK_OPEN}  Overview")))
            .on_hover_text("The book's figures and words")
            .clicked()
        {
            *act = Some(Act::Overview(index));
            ui.close();
        }
        let (mark_icon, mark_label, mark_tip) = if b.marked_read {
            (
                CHECK_CIRCLE,
                "Edit read mark…",
                "Change how many of its words count as known, or unmark it",
            )
        } else {
            (
                CHECK,
                "Mark as read…",
                "Count its most frequent words as known and take it off the reading path",
            )
        };
        if ui
            .button(icons::rich(ui, format!("{mark_icon}  {mark_label}")))
            .on_hover_text(mark_tip)
            .clicked()
        {
            *act = Some(Act::MarkRead(index));
            ui.close();
        }
        if b.at.is_some() || b.has_stats {
            ui.separator();
        }
        if b.at.is_some()
            && ui
                .button(icons::rich(
                    ui,
                    format!("{EYE_SLASH}  Remove from recently read"),
                ))
                .on_hover_text(
                    "Take it off Home without losing your place or reading stats; \
                     opening it in the reader brings it back",
                )
                .clicked()
        {
            *act = Some(Act::RemoveRecent(index));
            ui.close();
        }
        if (b.at.is_some() || b.has_stats)
            && ui
                .button(icons::rich(
                    ui,
                    format!("{ARROW_COUNTER_CLOCKWISE}  Reset reading data…"),
                ))
                .on_hover_text(
                    "Reset your saved page and remove all reading time and characters \
                     recorded for this book",
                )
                .clicked()
        {
            *act = Some(Act::ResetReading(index));
            ui.close();
        }
        ui.separator();
        if ui
            .button(icons::rich(
                ui,
                RichText::new(format!("{TRASH}  Delete from Library")).color(palette::error()),
            ))
            .on_hover_text(
                "Remove from the Library, with 夜读's copy of the book \
                 (the original file is not touched); can be undone for a few seconds",
            )
            .clicked()
        {
            *act = Some(Act::Delete(index));
            ui.close();
        }
    });
    btn.clicked()
}

/// The hero's cover: a click reads the book (EPUB) or opens its Overview.
fn hero_cover(ui: &mut Ui, b: &Shown, tex: Option<&TextureHandle>, act: &mut Option<Act>) -> Rect {
    let id = egui::Id::unique(("home hero", &b.id));
    let popup_id = id.with("menu");
    let menu_was_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let (rect, _) = ui.allocate_exact_size(HERO_COVER, Sense::hover());
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    let active = hovered || menu_was_open;
    let lift = ui
        .ctx()
        .animate_bool_with_time(id.with("lift"), active, 0.15);
    let drawn = rect.translate(vec2(0.0, -3.0 * lift));
    paint_cover(ui, drawn, tex, &b.title, &b.id, lift);
    let menu_clicked = cover_menu_button(ui, drawn, id, 0, b, 28.0, 8.0, active, act);
    let menu_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let tip = if b.readable {
        "Read it"
    } else {
        "Its Overview"
    };
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if !menu_open && !menu_was_open {
        resp.clone().on_hover_text(tip);
    }
    if resp.clicked() && !menu_clicked && !menu_was_open {
        *act = Some(if b.readable {
            Act::Read(0)
        } else {
            Act::Overview(0)
        });
    }
    rect
}

#[allow(clippy::too_many_arguments)]
fn hero_text(
    ui: &mut Ui,
    b: &Shown,
    info: Option<&BookInfo>,
    done: Option<f32>,
    cpm: f32,
    sum: &Summary,
    set: &rs::TrackerSettings,
    act: &mut Option<Act>,
) {
    let started = b.at.is_some();
    let kicker = match (started, b.finished) {
        (_, true) => "FINISHED",
        (true, false) => "CONTINUE READING",
        (false, _) => "START READING",
    };
    ui.add_space(6.0);
    ui.label(
        RichText::new(kicker)
            .size(11.5)
            .extra_letter_spacing(1.5)
            .color(palette::highlight()),
    );
    ui.add_space(4.0);
    ui.add(egui::Label::new(palette::bold_text(&b.title, 27.0).color(palette::strong())).wrap());
    ui.add_space(6.0);
    let mut meta: Vec<String> = Vec::new();
    if let (Some(at), Some(info)) = (b.at, info)
        && let Some(name) = chapter_name(&info.toc, at.spine as usize)
    {
        meta.push(name.to_owned());
    }
    if let Some(p) = done {
        if b.finished {
            meta.push("read to the end".to_owned());
        } else {
            meta.push(format!("{} read", percent(p)));
            if let Some(t) = time_left(b.han_total, p, cpm) {
                meta.push(t);
            }
        }
    } else if !started {
        if let Some(t) = time_left(b.han_total, 0.0, cpm) {
            meta.push(t.replace(" left", " to read"));
        }
        if b.han_total > 0 {
            meta.push(crate::plural(
                b.han_total,
                if b.korean { "syllable" } else { "character" },
            ));
        }
    }
    if let Some(at) = b.at {
        meta.push(format!(
            "last read {}",
            ago(rs::day_of(at.saved, set), sum.today)
        ));
    }
    if !meta.is_empty() {
        ui.add(
            egui::Label::new(
                RichText::new(meta.join("  ·  "))
                    .size(14.5)
                    .color(palette::weak()),
            )
            .wrap(),
        );
    }
    if started {
        ui.add_space(16.0);
        let w = ui.available_width().min(460.0);
        let (rect, _) = ui.allocate_exact_size(vec2(w, 6.0), Sense::hover());
        progress_bar(ui, rect, done.unwrap_or(0.0));
    }
    ui.add_space(24.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        if b.readable {
            let label = if b.finished {
                format!("{BOOK_OPEN}  Open book")
            } else if started {
                format!("{PLAY}  Continue reading")
            } else {
                format!("{PLAY}  Start reading")
            };
            if primary(ui, &label).clicked() {
                *act = Some(Act::Read(0));
            }
            if secondary(ui, "Overview")
                .on_hover_text("The book's figures and words")
                .clicked()
            {
                *act = Some(Act::Overview(0));
            }
        } else if primary(ui, "Overview").clicked() {
            *act = Some(Act::Overview(0));
        }
    });
}

/// Today's reading: the goal as a ring, and the streaks.
fn today(ui: &mut Ui, sum: &Summary, goal_edit: &mut Option<(u32, u64)>, act: &mut Option<Act>) {
    // As the goal measures it: listening folded in when it counts.
    let day = sum.goal_day(&sum.days.get(&sum.today).copied().unwrap_or_default());
    let goal = sum.goal.filter(|g| g.is_set());
    ui.add_space(6.0);
    ui.label(palette::bold_text("Today", 19.0).color(palette::strong()));
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let minutes = (day.read_secs / 60.0).floor() as u64;
        ring(
            ui,
            goal.map_or(0.0, |g| g.progress(&day)),
            &minutes.to_string(),
            "min",
            &ring_hover(goal.as_ref(), &day, sum.goal_listening),
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.add_space(14.0);
            ui.label(
                RichText::new(crate::plural(day.read_chars, "character"))
                    .size(14.0)
                    .color(palette::strong()),
            );
            let goal_text = match goal {
                Some(g) if g.met(&day) => format!("Goal met {CONFETTI}"),
                Some(g) => goal_words(&g),
                None => "No daily goal".to_owned(),
            };
            ui.label(icons::rich(
                ui,
                RichText::new(goal_text).color(palette::weak()),
            ));
            goal_menu(ui, goal.map(|g| (g.minutes, g.chars)), goal_edit, act);
        });
    });
    ui.add_space(16.0);
    let (current, best) = sum.read_streak;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if current > 0 {
            ui.label(icons::rich(
                ui,
                palette::bold_text(format!("{FIRE} {current}-day streak"), 14.5)
                    .color(palette::pick(palette::cat().peach, palette::ink::PEACH)),
            ));
        } else {
            ui.label(
                RichText::new("No streak yet")
                    .size(14.5)
                    .color(palette::weak()),
            )
            .on_hover_text("Read a minute or more on a day to start one");
        }
        if best > 0 {
            ui.label(
                RichText::new(format!("·  best {best}"))
                    .size(14.5)
                    .color(palette::weak()),
            );
        }
    });
}

/// "45 min a day" or "45 min + 5,000 chars a day".
/// The Today ring's hover text: the minutes in it, and what fills it.
fn ring_hover(goal: Option<&rs::Goal>, day: &rs::Day, listening: bool) -> String {
    let what = if listening {
        "Minutes read and listened to today, in every book."
    } else {
        "Minutes read today, in every book."
    };
    let Some(g) = goal else {
        return format!("{what} Set a daily goal to fill the ring.");
    };
    let mut s = format!(
        "{what} The ring is today's goal: {}% of it",
        (g.progress(day) * 100.0).floor()
    );
    if g.minutes > 0 && g.chars > 0 {
        s.push_str(", following whichever of minutes and characters is further behind");
    }
    s.push_str(if listening {
        ". Read aloud counts (Settings, \u{e270})."
    } else {
        ". Read aloud doesn't count."
    });
    s
}

fn goal_words(g: &rs::Goal) -> String {
    let mut what = Vec::new();
    if g.minutes > 0 {
        what.push(format!("{} min", g.minutes));
    }
    if g.chars > 0 {
        what.push(crate::plural(g.chars, "char"));
    }
    format!("Goal: {} a day", what.join(" + "))
}

/// The daily goal, set from Home as in the reader's Stats panel.
fn goal_menu(
    ui: &mut Ui,
    now: Option<(u32, u64)>,
    edit: &mut Option<(u32, u64)>,
    act: &mut Option<Act>,
) {
    let label = if now.is_some() {
        "Change goal…"
    } else {
        "Set a goal…"
    };
    let r = ui.menu_button(RichText::new(label).color(palette::accent()), |ui| {
        let e = edit.get_or_insert(now.unwrap_or((30, 0)));
        ui.label(palette::bold_text("Daily goal", 14.0));
        ui.add_space(4.0);
        egui::Grid::new("home_goal")
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label("Time");
                ui.add(egui::DragValue::new(&mut e.0).range(0..=600).suffix(" min"));
                ui.end_row();
                ui.label("Characters");
                ui.add(
                    egui::DragValue::new(&mut e.1)
                        .range(0..=200_000)
                        .speed(50.0)
                        .suffix(" chars"),
                );
                ui.end_row();
            });
        ui.label(
            RichText::new("Set a target to 0 to disable it. If you set both targets, you need to reach both. Changes apply from today.")
                .small()
                .color(palette::weak()),
        );
        ui.add_space(4.0);
        if ui.button("Save").clicked() {
            *act = Some(Act::Goal(e.0, e.1));
            ui.close();
        }
    });
    if r.inner.is_none() {
        *edit = None;
    }
}

/// The shelf: covers with their titles and how far each was read.
#[allow(clippy::too_many_arguments)]
fn shelf_row<'a>(
    ui: &mut Ui,
    shelf: &[&Shown],
    all: &[Shown],
    cover_of: &dyn Fn(&str) -> Option<&'a TextureHandle>,
    progress: &dyn Fn(&Shown) -> Option<f32>,
    sum: &Summary,
    set: &rs::TrackerSettings,
    act: &mut Option<Act>,
) {
    let title_h = palette::fit(ui, 36.0);
    let h = SHELF_COVER.y + 12.0 + 3.0 + 10.0 + title_h + 4.0 + palette::fit(ui, 14.0);
    let w = shelf.len() as f32 * (SHELF_COVER.x + SHELF_GAP) - SHELF_GAP;
    let (area, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let c = palette::cat();
    for (k, b) in shelf.iter().enumerate() {
        let i = all.iter().position(|x| x.id == b.id).unwrap_or(0);
        let x = area.min.x + k as f32 * (SHELF_COVER.x + SHELF_GAP);
        let rect = Rect::from_min_size(pos2(x, area.min.y + 6.0), SHELF_COVER);
        let id = egui::Id::unique(("home shelf", &b.id));
        let popup_id = id.with("menu");
        let menu_was_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
        let resp = ui.interact(rect, id, Sense::click());
        let hovered = ui.rect_contains_pointer(rect);
        let active = hovered || menu_was_open;
        let lift = ui
            .ctx()
            .animate_bool_with_time(id.with("lift"), active, 0.15);
        let drawn = rect.translate(vec2(0.0, -4.0 * lift));
        paint_cover(ui, drawn, cover_of(&b.id), &b.title, &b.id, lift);
        let menu_clicked = cover_menu_button(ui, drawn, id, i, b, 26.0, 6.0, active, act);
        let menu_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
        // The Overview, on the cover while it is pointed at.
        let mut overview_clicked = false;
        if hovered && !menu_open {
            let pill = Rect::from_center_size(
                pos2(drawn.center().x, drawn.max.y - 22.0),
                vec2(
                    palette::fit(ui, 84.0).min(SHELF_COVER.x - 8.0),
                    palette::fit(ui, 24.0),
                ),
            );
            let pr = ui.interact(pill, id.with("overview"), Sense::click());
            let fill = if pr.hovered() { c.surface1 } else { c.base };
            ui.painter()
                .rect_filled(pill, 12.0, fill.gamma_multiply(0.94));
            ui.painter().text(
                pill.center(),
                Align2::CENTER_CENTER,
                "Overview",
                FontId::proportional(12.0),
                c.text,
            );
            if pr
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("The book's figures and words")
                .clicked()
            {
                overview_clicked = true;
                *act = Some(Act::Overview(i));
            }
        }
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if !menu_open && !menu_was_open {
            resp.clone().on_hover_text(format!("Read {}", b.title));
        }
        if resp.clicked() && !menu_clicked && !overview_clicked && !menu_was_open {
            *act = Some(Act::Read(i));
        }
        // How far, under the cover; then the title, two lines at most.
        let by = rect.max.y + 12.0;
        let done = progress(b);
        progress_bar(
            ui,
            Rect::from_min_size(pos2(x, by), vec2(SHELF_COVER.x, 3.0)),
            done.unwrap_or(0.0),
        );
        let mut job = egui::text::LayoutJob::simple(
            b.title.clone(),
            FontId::proportional(13.0),
            palette::strong(),
            SHELF_COVER.x,
        );
        job.wrap.max_rows = 2;
        job.wrap.break_anywhere = true;
        let g = ui.painter().layout_job(job);
        let ty = by + 3.0 + 10.0;
        let title_end = ty + g.size().y;
        ui.painter().galley(pos2(x, ty), g, palette::strong());
        let mut note = match done {
            Some(p) if b.finished || p >= 0.999 => "Finished".to_owned(),
            Some(p) => percent(p),
            None => String::new(),
        };
        if let Some(at) = b.at {
            let when = ago_short(rs::day_of(at.saved, set), sum.today);
            note = if note.is_empty() {
                when
            } else {
                format!("{note} · {when}")
            };
        }
        ui.painter().text(
            pos2(x, title_end + 4.0),
            Align2::LEFT_TOP,
            note,
            FontId::proportional(11.5),
            palette::weak(),
        );
    }
}

/// This year's reading, a small square a day, weeks across (as in
/// Library Stats); the days still to come are dimmed.
fn year(ui: &mut Ui, sum: &Summary, act: &mut Option<Act>) {
    const SHORT: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (y, _, _) = rs::civil(sum.today as i64);
    let first = rs::days_from_civil(y, 1, 1) as i32;
    let n = rs::days_from_civil(y + 1, 1, 1) as i32 - first;
    // The calendar shows both languages: a day counts if either was read.
    let ko = &sum.korean.days;
    let read_secs = sum
        .goal_day(&rs::sum_range(&sum.days, first, sum.today + 1))
        .read_secs
        + sum
            .goal_day(&rs::sum_range(ko, first, sum.today + 1))
            .read_secs;
    let days_read = (first..=sum.today)
        .filter(|d| {
            both_days(sum.days.get(d), ko.get(d)).is_some_and(|v| sum.goal_day(&v).read_secs >= 1.0)
        })
        .count();
    ui.horizontal(|ui| {
        ui.label(palette::bold_text(y.to_string(), 19.0).color(palette::strong()));
        ui.label(
            RichText::new(if days_read > 0 {
                format!(
                    "{} read on {}",
                    mins(read_secs),
                    crate::plural(days_read as u64, "day")
                )
            } else {
                "nothing read yet".to_owned()
            })
            .size(14.5)
            .color(palette::weak()),
        );
        if ui.link("Reading activity ›").clicked() {
            *act = Some(Act::Activity);
        }
    });
    ui.add_space(10.0);
    let months: Vec<(i32, &str)> = (1..=12)
        .map(|m| (rs::days_from_civil(y, m, 1) as i32, SHORT[m as usize - 1]))
        .collect();
    let shades = calendar_shades();
    // Small squares: the calendar's cells grow with its width, so it is
    // given about 11 points a week.
    ui.scope(|ui| {
        ui.set_max_width(YEAR_W.min(ui.available_width()));
        charts::calendar(
            ui,
            charts::Calendar {
                first,
                weekday: rs::weekday(first),
                n,
                months: &months,
                shades,
                ring: palette::good(),
                focus: Some((first, sum.today + 1)),
            },
            &|i, want_hover| {
                let d = first + i;
                let (zh, k) = (sum.days.get(&d), ko.get(&d));
                let v = both_days(zh, k)?;
                let goal = sum.goal_days.contains(&d);
                Some(charts::CalDay {
                    level: day_level(&sum.goal_day(&v)),
                    ring: goal,
                    hover: if want_hover {
                        day_hover_split(d, zh, k, goal, sum.goal_listening, sum.speed_audio)
                    } else {
                        String::new()
                    },
                })
            },
        );
    });
    ui.add_space(8.0);
    let weak = palette::weak();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.label(RichText::new("Less").small().color(weak));
        for (s, tip) in shades
            .into_iter()
            .zip(crate::library_reading::CALENDAR_LEGEND)
        {
            let (r, response) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().rect_filled(r, 2.0, s);
            response.on_hover_text(tip);
        }
        ui.label(RichText::new("More").small().color(weak))
            .on_hover_text("Under 15 min, 15–30, 30–60, an hour or more");
        if sum.goal.is_some() || !sum.goal_days.is_empty() {
            ui.add_space(10.0);
            let (r, response) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().rect_stroke(
                r.shrink(0.5),
                2.0,
                Stroke::new(1.5, palette::good()),
                StrokeKind::Inside,
            );
            response.on_hover_text("Daily reading goal met");
            ui.label(RichText::new("goal met").small().color(weak));
        }
    });
}

/// Books finished, time and characters read, and words known.
fn totals(
    ui: &mut Ui,
    sum: &Summary,
    set: &rs::TrackerSettings,
    known: Option<(u64, u64)>,
    w: f32,
) {
    ui.label(palette::bold_text("All time", 19.0).color(palette::strong()));
    ui.add_space(12.0);
    let (y, m, _) = rs::civil(sum.today as i64);
    let month_start = rs::days_from_civil(y, m as i64, 1) as i32;
    let this_month = sum.goal_day(&rs::sum_range(&sum.days, month_start, sum.today + 1));
    let all_totals = sum.goal_day(&sum.totals);
    let finished_month = |korean: bool| {
        sum.books
            .iter()
            .filter(|(_, b)| b.korean == korean)
            .filter_map(|(_, b)| b.finished)
            .filter(|&t| rs::day_of(t, set) >= month_start)
            .count()
    };
    let time = hours(all_totals.read_secs);
    let month_note = |s: String| format!("{s} this month");
    let tiles: [(String, &str, String); 4] = [
        (
            fmt_int(sum.books_finished as u64),
            if sum.books_finished == 1 {
                "book finished"
            } else {
                "books finished"
            },
            month_note(finished_month(false).to_string()),
        ),
        (
            time,
            "reading",
            if this_month.read_secs >= 1.0 {
                month_note(mins(this_month.read_secs))
            } else {
                "none this month".to_owned()
            },
        ),
        (
            charts::compact(all_totals.read_chars as f64),
            "characters read",
            month_note(charts::compact(this_month.read_chars as f64)),
        ),
        match known {
            Some((words, chars)) => (
                fmt_int(words),
                "words known",
                crate::plural(chars, "character"),
            ),
            None => (
                "–".to_owned(),
                "words known",
                "Anki or word lists set it".to_owned(),
            ),
        },
    ];
    tile_rows(ui, &tiles, w);
    // Korean reading, once there is any: figures of its own, never added
    // into the Chinese ones.
    let k = &sum.korean;
    if !k.is_empty() {
        ui.add_space(14.0);
        ui.label(palette::bold_text("Korean", 16.0).color(palette::strong()));
        ui.add_space(10.0);
        let k_month = sum.goal_day(&rs::sum_range(&k.days, month_start, sum.today + 1));
        let k_totals = sum.goal_day(&k.totals);
        let ko_tiles: [(String, &str, String); 4] = [
            (
                fmt_int(k.books_finished as u64),
                if k.books_finished == 1 {
                    "book finished"
                } else {
                    "books finished"
                },
                month_note(finished_month(true).to_string()),
            ),
            (
                hours(k_totals.read_secs),
                "reading",
                if k_month.read_secs >= 1.0 {
                    month_note(mins(k_month.read_secs))
                } else {
                    "none this month".to_owned()
                },
            ),
            (
                charts::compact(k_totals.read_chars as f64),
                "syllables read",
                month_note(charts::compact(k_month.read_chars as f64)),
            ),
            match k.speed {
                Some(v) => (
                    format!("{v:.0}"),
                    "syllables a minute",
                    "over the last 30 days".to_owned(),
                ),
                None => (
                    "–".to_owned(),
                    "syllables a minute",
                    "after 10 minutes of reading".to_owned(),
                ),
            },
        ];
        tile_rows(ui, &ko_tiles, w);
    }
}

/// Reading time: minutes under an hour, else hours.
fn hours(secs: f64) -> String {
    let hours = secs / 3600.0;
    if secs < 3600.0 {
        mins(secs)
    } else if hours < 10.0 {
        format!("{hours:.1} h")
    } else {
        format!("{} h", fmt_int(hours.round() as u64))
    }
}

/// Figure tiles, in one row when four fit at a readable width (`w`), else
/// two by two.
fn tile_rows(ui: &mut Ui, tiles: &[(String, &str, String)], w: f32) {
    let gap = 16.0;
    let per_row = if w >= 4.0 * 180.0 + 3.0 * gap { 4 } else { 2 };
    let tile_w = ((w - gap * (per_row - 1) as f32) / per_row as f32).floor();
    for row in tiles.chunks(per_row) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (value, label, note) in row {
                tile(ui, tile_w, value, label, note);
            }
        });
        ui.add_space(gap - 5.0);
    }
}

fn tile(ui: &mut Ui, w: f32, value: &str, label: &str, note: &str) {
    palette::card()
        .inner_margin(egui::Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width(w - 36.0);
            // The card sits in a row: its lines go down.
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(palette::bold_text(value, 26.0).color(palette::strong()));
                ui.label(RichText::new(label).size(14.0).color(palette::strong()));
                ui.label(RichText::new(note).size(12.0).color(palette::weak()));
            });
        });
}

/// An empty Library: a place to drop books, and what to do first.
fn welcome(ui: &mut Ui, act: &mut Option<Act>) {
    column(ui, 760.0, |ui, w| {
        ui.add_space(56.0);
        ui.vertical_centered(|ui| {
            ui.label(palette::bold_text("Welcome to 夜读", 30.0).color(palette::strong()));
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "See how much of a Chinese book you already know, then read it here.",
                )
                .size(15.5)
                .color(palette::weak()),
            );
        });
        ui.add_space(32.0);
        let c = palette::cat();
        let (rect, resp) =
            ui.allocate_exact_size(vec2(w, 150.0 + palette::fit(ui, 60.0)), Sense::click());
        let dragging = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let lit = dragging || resp.hovered();
        let p = ui.painter();
        p.rect_filled(
            rect,
            16.0,
            if lit {
                palette::mix(c.mauve, c.base, 0.12)
            } else {
                c.base
            },
        );
        let edge = if lit { c.mauve } else { c.overlay0 };
        let r = rect.shrink(1.0);
        let pts = [
            r.left_top() + vec2(16.0, 0.0),
            r.right_top() - vec2(16.0, 0.0),
            r.right_top() + vec2(0.0, 16.0),
            r.right_bottom() - vec2(0.0, 16.0),
            r.right_bottom() - vec2(16.0, 0.0),
            r.left_bottom() + vec2(16.0, 0.0),
            r.left_bottom() - vec2(0.0, 16.0),
            r.left_top() + vec2(0.0, 16.0),
        ];
        for k in (0..8).step_by(2) {
            p.extend(egui::Shape::dashed_line(
                &[pts[k], pts[k + 1]],
                Stroke::new(1.5, edge),
                8.0,
                6.0,
            ));
        }
        // The rounded corners, as quarter circles.
        for (centre, from) in [
            (r.left_top() + vec2(16.0, 16.0), 2.0),
            (r.right_top() + vec2(-16.0, 16.0), 3.0),
            (r.right_bottom() + vec2(-16.0, -16.0), 0.0),
            (r.left_bottom() + vec2(16.0, -16.0), 1.0),
        ] {
            let arc: Vec<Pos2> = (0..=8)
                .map(|i| {
                    let a = (from + i as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
                    centre + 16.0 * vec2(a.cos(), a.sin())
                })
                .collect();
            p.add(egui::Shape::line(arc, Stroke::new(1.5, edge)));
        }
        let inner = rect.shrink2(vec2(24.0, 36.0));
        // Inside the zone, without moving the page's cursor.
        {
            let ui = &mut ui.new_child(
                UiBuilder::new()
                    .max_rect(inner)
                    .layout(Layout::top_down(Align::Center)),
            );
            {
                ui.label(icons::glyph(ui.ctx(), BOOKS, false).size(34.0));
                ui.add_space(6.0);
                let text = if drop_works() {
                    "Drop .epub or .txt files here"
                } else {
                    "Choose .epub or .txt files"
                };
                ui.label(palette::bold_text(text, 18.0).color(palette::strong()));
                ui.add_space(12.0);
                if primary(ui, &format!("{FOLDER_OPEN}  Add books…")).clicked() {
                    *act = Some(Act::Open);
                }
            }
        }
        if resp.clicked() {
            *act = Some(Act::Open);
        }
        ui.add_space(SECTION);
        let steps: [(&str, &str); 3] = [
            (
                "Add a book",
                "Each one is analysed and kept in your Library, with its figures and words.",
            ),
            (
                "Say what you know",
                "Your Anki cards, HSK or TOCFL levels, or your own word lists.",
            ),
            (
                "Read",
                "Read EPUBs and text files here, with a pop-up dictionary. Your reading time and streaks show on this page.",
            ),
        ];
        let wide = w >= 600.0;
        let gap = 28.0;
        let step_w = if wide {
            ((w - 2.0 * gap) / 3.0).floor()
        } else {
            w
        };
        let mut draw = |ui: &mut Ui, k: usize| {
            let (title, text) = steps[k];
            ui.vertical(|ui| {
                ui.set_width(step_w);
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 13.0, c.mauve);
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        (k + 1).to_string(),
                        palette::bold(14.0),
                        c.crust,
                    );
                    ui.label(palette::bold_text(title, 16.0).color(palette::strong()));
                });
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(RichText::new(text).size(13.5).color(palette::weak())).wrap(),
                );
                if k == 1 {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(icons::rich(ui, format!("{CARDS} Anki…")))
                            .clicked()
                        {
                            *act = Some(Act::Anki);
                        }
                        if ui
                            .button(icons::rich(ui, format!("{LIST_CHECKS} Vocabulary levels…")))
                            .clicked()
                        {
                            *act = Some(Act::Known);
                        }
                    });
                }
            });
        };
        if wide {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for k in 0..3 {
                    draw(ui, k);
                }
            });
        } else {
            for k in 0..3 {
                draw(ui, k);
                ui.add_space(18.0);
            }
        }
        ui.add_space(SECTION);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapter_name_is_the_last_entry_at_or_before() {
        let toc = vec![
            (0, "Cover".to_owned()),
            (2, "Chapter 1".to_owned()),
            (2, "Chapter 1, part 2".to_owned()),
            (5, "Chapter 2".to_owned()),
        ];
        assert_eq!(chapter_name(&toc, 1), Some("Cover"));
        assert_eq!(chapter_name(&toc, 3), Some("Chapter 1"));
        assert_eq!(chapter_name(&toc, 9), Some("Chapter 2"));
        assert_eq!(chapter_name(&[], 3), None);
    }

    #[test]
    fn time_left_rounds_long_times_to_five_minutes() {
        assert_eq!(time_left(0, 0.0, 300.0), None);
        assert_eq!(time_left(1000, 0.0, 0.0), None);
        assert_eq!(time_left(3000, 0.0, 300.0).unwrap(), "about 10 min left");
        assert_eq!(time_left(3000, 0.5, 300.0).unwrap(), "about 5 min left");
        // 250 min → 4 h 10 min; 252 → 4 h 10; 253 → 4 h 15.
        assert_eq!(
            time_left(75_000, 0.0, 300.0).unwrap(),
            "about 4 h 10 min left"
        );
        assert_eq!(
            time_left(75_600, 0.0, 300.0).unwrap(),
            "about 4 h 10 min left"
        );
        assert_eq!(
            time_left(75_900, 0.0, 300.0).unwrap(),
            "about 4 h 15 min left"
        );
        assert_eq!(time_left(72_000, 0.0, 300.0).unwrap(), "about 4 h left");
        assert_eq!(
            time_left(100, 0.999, 300.0).unwrap(),
            "less than a minute left"
        );
    }

    #[test]
    fn shelf_fits_whole_covers() {
        assert_eq!(shelf_fits(100.0), 1);
        assert_eq!(shelf_fits(120.0), 1);
        assert_eq!(shelf_fits(264.0), 2);
        assert_eq!(shelf_fits(MAX_W), 7);
    }

    #[test]
    fn cover_uv_cuts_the_long_side_evenly() {
        let r = cover_uv(vec2(200.0, 200.0), 0.5);
        assert!((r.min.x - 0.25).abs() < 1e-6 && (r.max.x - 0.75).abs() < 1e-6);
        assert_eq!((r.min.y, r.max.y), (0.0, 1.0));
        let r = cover_uv(vec2(100.0, 400.0), 0.5);
        assert!((r.min.y - 0.25).abs() < 1e-6 && (r.max.y - 0.75).abs() < 1e-6);
    }

    #[test]
    fn percent_rounds_down_and_shows_a_start() {
        assert_eq!(percent(0.0), "0%");
        assert_eq!(percent(0.004), "<1%");
        assert_eq!(percent(0.429), "42%");
        assert_eq!(percent(1.0), "100%");
    }

    #[test]
    fn ago_reads_naturally() {
        assert_eq!(ago(10, 10), "today");
        assert_eq!(ago(9, 10), "yesterday");
        assert_eq!(ago(7, 10), "3 days ago");
        assert_eq!(ago_short(0, 20), "2 wk ago");
        assert_eq!(ago_short(0, 90), "3 mo ago");
    }

    #[test]
    fn greeting_by_hour() {
        assert_eq!(greeting(4), "Good evening");
        assert_eq!(greeting(9), "Good morning");
        assert_eq!(greeting(13), "Good afternoon");
        assert_eq!(greeting(21), "Good evening");
    }

    #[test]
    fn ring_goes_red_to_green() {
        let c = &palette::MOCHA;
        assert_eq!(ring_colour(c, 0.0), c.red);
        assert_eq!(ring_colour(c, 0.45), c.peach);
        assert_eq!(ring_colour(c, 0.75), c.yellow);
        assert_eq!(ring_colour(c, 1.0), c.green);
        assert_eq!(ring_colour(c, 1.7), c.green);
        let mid = ring_colour(c, 0.2);
        assert!(mid != c.red && mid != c.peach);
    }

    #[test]
    fn ring_hover_says_what_fills_it() {
        let day = rs::Day {
            read_secs: 600.0,
            read_chars: 3000,
            ..rs::Day::default()
        };
        assert!(ring_hover(None, &day, false).ends_with("Set a daily goal to fill the ring."));
        let minutes = rs::Goal {
            minutes: 30,
            ..rs::Goal::default()
        };
        let t = ring_hover(Some(&minutes), &day, false);
        assert!(t.contains("today's goal: 33% of it."), "{t}");
        assert!(!t.contains("further behind"), "{t}");
        let both = rs::Goal {
            chars: 10_000,
            ..minutes
        };
        let t = ring_hover(Some(&both), &day, false);
        assert!(t.contains("30% of it, following whichever"), "{t}");
        let t = ring_hover(Some(&minutes), &day, true);
        assert!(t.starts_with("Minutes read and listened to today"), "{t}");
        assert!(
            t.ends_with(&format!(
                "Read aloud counts (Settings, {}).",
                crate::icons::GEAR
            )),
            "{t}"
        );
    }

    #[test]
    fn cover_menu_opens_on_hover_click_without_triggering_read() {
        let ctx = egui::Context::default();
        let b = Shown {
            id: "book-1".to_owned(),
            title: "Test Book".to_owned(),
            path: PathBuf::from("test.epub"),
            readable: true,
            traditional: false,
            korean: false,
            han_total: 10_000,
            at: Some(LeftAt {
                spine: 1,
                offset: 50,
                saved: 100,
                source: None,
            }),
            finished: false,
            has_stats: true,
            marked_read: false,
        };
        let mut cover_rect = Rect::NOTHING;
        let run = |events: Vec<egui::Event>, cover_rect: &mut Rect| -> (Option<Act>, bool) {
            let mut act = None;
            let mut menu_open = false;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    *cover_rect = hero_cover(ui, &b, None, &mut act);
                    let id = egui::Id::unique(("home hero", &b.id));
                    menu_open = egui::Popup::is_id_open(ui.ctx(), id.with("menu"));
                });
            });
            out.textures_delta.clear();
            (act, menu_open)
        };
        // Frame 1: lay out cover, pointer absent.
        let (act, open) = run(vec![], &mut cover_rect);
        assert!(act.is_none() && !open);

        // Top-right button center on the hero cover (size 28, inset 8, lifted up to 3px).
        let btn_pos = pos2(cover_rect.max.x - 8.0 - 14.0, cover_rect.min.y + 8.0 + 14.0);
        // Hover over the cover so the `…` button appears.
        let (act, open) = run(vec![egui::Event::PointerMoved(btn_pos)], &mut cover_rect);
        assert!(act.is_none() && !open);

        // Click the `…` button: opens menu and must NOT trigger Read.
        let (act, open) = run(
            vec![
                egui::Event::PointerMoved(btn_pos),
                egui::Event::PointerButton {
                    pos: btn_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: btn_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut cover_rect,
        );
        assert!(act.is_none(), "clicking ... must not trigger cover click");
        assert!(open, "clicking ... must open the cover menu");

        // Moving pointer away from the cover keeps the menu open.
        let away = pos2(cover_rect.max.x + 120.0, cover_rect.max.y + 120.0);
        let (act, open) = run(vec![egui::Event::PointerMoved(away)], &mut cover_rect);
        assert!(act.is_none());
        assert!(open, "menu must stay open when pointer leaves cover");

        // Clicking on the cover center while menu is open closes the menu without reading.
        let center = cover_rect.center();
        let (act, open) = run(
            vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut cover_rect,
        );
        assert!(act.is_none(), "dismissing menu on cover must not open book");
        assert!(!open, "clicking outside menu must close it");

        // Clicking the cover center now (with menu closed) reads the book.
        let (act, open) = run(
            vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut cover_rect,
        );
        assert!(matches!(act, Some(Act::Read(0))));
        assert!(!open);
    }

    /// The mauve buttons keep their size when hovered or pressed but change
    /// colour, and the compact one is as big as the menu button beside it.
    #[test]
    fn filled_buttons_keep_their_size() {
        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::default();
        crate::icons::install(&mut defs);
        ctx.set_fonts(defs);
        palette::install(&ctx);
        // The rects of Read, Export and Overview, and the fill painted at each.
        let run = |events: Vec<egui::Event>| -> ([Rect; 3], [Option<Color32>; 3]) {
            let mut rects = [Rect::NOTHING; 3];
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        rects[0] = primary_compact(ui, &format!("{BOOK_OPEN} Read")).rect;
                        rects[1] = ui
                            .menu_button(icons::rich(ui, format!("{CARET_RIGHT} Export")), |_| {})
                            .response
                            .rect;
                    });
                    rects[2] = primary(ui, "Overview").rect;
                });
            });
            out.textures_delta.clear();
            let fills = rects.map(|r| {
                out.shapes.iter().find_map(|c| match &c.shape {
                    egui::Shape::Rect(s) if s.rect == r => Some(s.fill),
                    _ => None,
                })
            });
            (rects, fills)
        };
        let [idle_fill, hover_fill, press_fill] = filled_fills();
        let (idle, fills) = run(vec![]);
        assert_eq!(fills[0], Some(idle_fill));
        assert_eq!(fills[2], Some(idle_fill));
        idle.iter()
            .for_each(|r| assert!(r.is_positive(), "{idle:?}"));
        assert_eq!(
            idle[0].height(),
            idle[1].height(),
            "compact vs menu button: {idle:?}"
        );
        for i in [0, 2] {
            let p = idle[i].center();
            let (hovered, fills) = run(vec![egui::Event::PointerMoved(p)]);
            assert_eq!(hovered[i], idle[i], "button {i} hovered");
            assert_eq!(fills[i], Some(hover_fill), "button {i} hovered");
            let (pressed, fills) = run(vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ]);
            assert_eq!(pressed[i], idle[i], "button {i} pressed");
            assert_eq!(fills[i], Some(press_fill), "button {i} pressed");
            run(vec![egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }]);
        }
    }

    /// The capital height and the filled icon each centre on the button.
    #[test]
    fn large_buttons_centre_letters_and_icon() {
        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::default();
        crate::icons::install(&mut defs);
        ctx.set_fonts(defs);
        palette::install(&ctx);
        let raw = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            ..Default::default()
        };
        let mut rects = [Rect::NOTHING; 2];
        // Twice: the first pass only loads the fonts.
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out.textures_delta.clear();
            out = ctx.run_ui(raw(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        rects[0] = primary(ui, &format!("{PLAY}  Continue reading")).rect;
                        rects[1] = secondary(ui, "Overview").rect;
                    });
                });
            });
        }
        out.textures_delta.clear();
        let mut texts = Vec::new();
        fn walk(s: &egui::Shape, out: &mut Vec<egui::epaint::TextShape>) {
            match s {
                egui::Shape::Text(t) => out.push(t.clone()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        // The painted labels (egui's own are in transparent ink).
        let shown: Vec<_> = texts
            .iter()
            .filter(|t| {
                t.galley
                    .job
                    .sections
                    .iter()
                    .any(|s| s.format.color != Color32::TRANSPARENT)
            })
            .collect();
        let find = |text: &str| {
            *shown
                .iter()
                .find(|t| t.galley.job.text.trim() == text)
                .unwrap_or_else(|| panic!("{text} not painted"))
        };
        // The ink of a glyph: top and bottom on screen.
        let ink = |t: &egui::epaint::TextShape, c: char| {
            let row = &t.galley.rows[0];
            let g = row.glyphs.iter().find(|g| g.chr == c).unwrap();
            let top = t.pos.y + row.pos.y + g.pos.y + g.uv_rect.offset.y;
            (top, top + g.uv_rect.size.y, t.pos.y + row.pos.y + g.pos.y)
        };
        for (rect, text, cap) in [
            (rects[0], "Continue reading", 'C'),
            (rects[1], "Overview", 'O'),
        ] {
            let t = find(text);
            let (cap_top, _, base) = ink(t, cap);
            let line = (cap_top + base) / 2.0;
            let mid = rect.center().y;
            assert!(
                (line - mid).abs() <= 0.75,
                "{text}: line {line}, middle {mid}"
            );
            if text == "Continue reading" {
                let icon = find(&PLAY.to_string());
                assert!(
                    icon.galley.job.sections[0].format.font_id.family
                        != FontId::proportional(1.0).family
                );
                let (top, bottom, _) = ink(icon, PLAY);
                let centre = (top + bottom) / 2.0;
                assert!((centre - mid).abs() <= 0.75, "icon {centre}, middle {mid}");
                assert!(icon.pos.x < t.pos.x, "icon before the text");
            }
        }
    }
}
