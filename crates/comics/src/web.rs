//! "Read on the web" (`docs/comics-plan.md` §7): what the script in a page
//! tells us, the text read from its pictures, and addresses. Everything a
//! page sends is untrusted: it can carry positions and visible text only.

use crate::bubbles::{Bubble, Direction, KoreanSpace, bubbles};
use crate::drawn::is_fixed;
use crate::text::{CharBox, Line, Rect};
use hanstat_reading_core::lang::Lang;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Runs at the start of every document, in its frames too.
pub const SCRIPT: &str = include_str!("web.js");

const LONGEST_MESSAGE: usize = 256 << 10;
const PICTURES: usize = 40;
/// Pictures whose text is remembered.
const KEPT: usize = 4000;
/// A picture is this wide in its own units, whatever its size on the screen.
const UNITS: f32 = 1000.0;

/// A picture on the page. Those named with `*` are drawn by the page itself
/// and may show something else at any time.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub name: String,
    /// In the view, CSS pixels.
    pub rect: Rect,
    /// The top and bottom of what no bar of the page covers.
    shown: (f32, f32),
}

impl Picture {
    pub(crate) fn seen(&self, area: &Rect) -> Option<Rect> {
        let (y0, y1) = (area.y0.max(self.shown.0), area.y1.min(self.shown.1));
        (y1 > y0).then(|| shared(&self.rect, &Rect::new(area.x0, y0, area.x1, y1)))?
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub width: f32,
    pub height: f32,
    /// Screen pixels for one CSS pixel.
    pub density: f32,
    /// How much larger than the whole page, in 夜读's own reader; not above 1
    /// elsewhere.
    pub zoom: f32,
    /// Pictures the page draws may have changed.
    pub fresh: bool,
    pub pictures: Vec<Picture>,
    /// Bars and buttons of the page over what it draws.
    bars: Vec<Rect>,
}

impl View {
    /// Fingers rarely leave a page at exactly its size.
    pub fn is_zoomed(&self) -> bool {
        self.zoom > 1.01
    }

    /// A chapter gets larger in 夜读's reader, but no sharper: zooming in is no
    /// reason to read it again.
    fn sharpness(&self) -> f32 {
        self.density / self.zoom.max(1.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// Scrolled or resized, else only a picture changed.
    Moved(bool),
    View(View),
    Point {
        x: f32,
        y: f32,
        keys: Keys,
    },
    Left,
    Down,
    /// The modifiers that are held now. No other key is ever taken from a
    /// page: its own scripts can send these messages too, and would press
    /// 夜读's shortcuts.
    Keys(Keys),
    /// Real text of the page, and the byte asked about.
    Text(Bubble, usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub meta: bool,
}

impl Keys {
    fn new(bits: u8) -> Self {
        Self {
            shift: bits & 1 != 0,
            control: bits & 2 != 0,
            alt: bits & 4 != 0,
            meta: bits & 8 != 0,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "k", rename_all = "snake_case", deny_unknown_fields)]
enum Raw {
    Moved {
        s: bool,
    },
    View {
        w: f32,
        h: f32,
        d: f32,
        #[serde(default)]
        z: f32,
        #[serde(default)]
        fresh: bool,
        pics: Vec<(String, f32, f32, f32, f32)>,
        #[serde(default)]
        bars: Vec<[f32; 4]>,
    },
    Point {
        x: f32,
        y: f32,
        m: u8,
    },
    Left,
    Down,
    Keys {
        m: u8,
    },
    Text {
        x: f32,
        y: f32,
        t: String,
        b: Vec<[f32; 4]>,
        v: bool,
    },
}

/// `None` for anything that is not exactly what the script sends.
pub fn message(json: &str) -> Option<Message> {
    if json.len() > LONGEST_MESSAGE {
        return None;
    }
    let sane = |v: f32| v.is_finite() && v.abs() < 1e7;
    Some(match serde_json::from_str(json).ok()? {
        Raw::Moved { s } => Message::Moved(s),
        Raw::Left => Message::Left,
        Raw::Down => Message::Down,
        Raw::View {
            w,
            h,
            d,
            z,
            fresh,
            pics,
            bars,
        } => {
            if !(sane(w) && sane(h) && (0.1..=16.0).contains(&d) && w >= 1.0 && h >= 1.0) {
                return None;
            }
            let bars = bars.into_iter().take(PICTURES);
            let bars: Vec<Rect> = bars
                .filter(|b| b.iter().all(|v| sane(*v)))
                .map(|b| Rect::new(b[0], b[1], b[2], b[3]))
                .collect();
            let pictures = pics
                .into_iter()
                .take(PICTURES)
                .filter(|p| [p.1, p.2, p.3, p.4].into_iter().all(sane))
                .filter(|p| p.3 >= 100.0 && p.4 >= 20.0 && p.0.len() <= 2000)
                .map(|(name, x, y, w, h)| {
                    let rect = Rect::new(x, y, x + w, y + h);
                    let shown = shown(&name, &rect, &bars);
                    Picture { name, rect, shown }
                })
                .collect();
            Message::View(View {
                width: w,
                height: h,
                density: d,
                zoom: if sane(z) { z } else { 1.0 },
                fresh,
                pictures,
                bars,
            })
        }
        Raw::Point { x, y, m } if sane(x) && sane(y) => Message::Point {
            x,
            y,
            keys: Keys::new(m),
        },
        Raw::Keys { m } => Message::Keys(Keys::new(m)),
        Raw::Text { x, y, t, b, v } => {
            if b.len() > 400
                || b.len() != t.chars().count()
                || !b.iter().flatten().all(|v| sane(*v))
            {
                return None;
            }
            let chars = t.char_indices().zip(b).filter(|(_, r)| r[2] > r[0]);
            let chars = chars.map(|((at, c), r)| CharBox {
                start: at as u32,
                end: (at + c.len_utf8()) as u32,
                rect: Rect::new(r[0], r[1], r[2], r[3]),
            });
            let bubble = Bubble::placed(t.clone(), v, chars.collect())?;
            let on = bubble.chars.iter().find(|c| c.rect.contains(x, y))?;
            let at = on.start as usize;
            Message::Text(bubble, at)
        }
        _ => return None,
    })
}

/// A line, and whether it was cut off at the edge of what was visible.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Found {
    line: Line,
    cut: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Read {
    rect: Rect,
    /// Picture pixels for one of [`UNITS`].
    sharp: f32,
}

/// What was read in one picture, in its own [`UNITS`].
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PictureText {
    height: f32,
    read: Vec<Read>,
    found: Vec<Found>,
}

/// The text of the pictures seen on a site, by their place in the picture:
/// scrolling back finds it again, and what was half visible is completed.
#[derive(Default)]
pub struct WebText {
    pictures: HashMap<String, (u64, PictureText)>,
    clock: u64,
}

/// Part of the view to read in one go, CSS pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub rect: Rect,
}

/// Top and bottom.
type Band = (f32, f32);

impl WebText {
    pub fn clear(&mut self) {
        self.pictures.clear();
    }

    pub fn get(&self, name: &str) -> Option<&PictureText> {
        self.pictures.get(name).map(|p| &p.1)
    }

    /// Text that was kept from an earlier visit.
    pub fn put(&mut self, name: &str, text: PictureText) {
        self.pictures.insert(name.to_owned(), (self.clock, text));
    }

    /// Takes what is visible as read, after reading it has failed.
    pub fn give_up(&mut self, view: &View) {
        for part in self.parts(view) {
            self.merge(view, &part, Vec::new());
        }
    }

    /// Only pictures with an address of their own can be found again.
    pub fn lasts(name: &str) -> bool {
        name.starts_with("https://") || name.starts_with("http://")
    }

    /// What has to be read before every word on the screen is known.
    pub fn parts(&self, view: &View) -> Vec<Part> {
        let screen = Rect::new(0.0, 0.0, view.width, view.height);
        // Slices of one long picture, and the two pages of a spread, touch.
        let mut groups: Vec<(Rect, Option<Band>)> = Vec::new();
        for p in &view.pictures {
            let Some(seen) = p.seen(&screen) else {
                continue;
            };
            let needed = self.unread(p, &seen, view);
            let mut group = (seen, needed);
            groups.retain(|g| {
                let near = g.0.x0 <= group.0.x1 + 2.0
                    && group.0.x0 <= g.0.x1 + 2.0
                    && g.0.y0 <= group.0.y1 + 2.0
                    && group.0.y0 <= g.0.y1 + 2.0;
                if near {
                    let new = match (g.1, group.1) {
                        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
                        (a, b) => a.or(b),
                    };
                    group = (g.0.union(&group.0), new);
                }
                !near
            });
            groups.push(group);
        }
        groups
            .into_iter()
            .filter(|(rect, _)| rect.width() >= 40.0 && rect.height() >= 24.0)
            .filter_map(|(rect, new)| Some((rect, new?)))
            .map(|(rect, new)| Part {
                // After scrolling, only what came into view.
                rect: if new.1 - new.0 < rect.height() * 0.8 {
                    Rect::new(rect.x0, new.0, rect.x1, new.1)
                } else {
                    rect
                },
            })
            .collect()
    }

    /// The top and bottom, in the view, of what nobody has read yet.
    fn unread(&self, p: &Picture, seen: &Rect, view: &View) -> Option<Band> {
        let all = Some((seen.y0, seen.y1));
        let Some((_, text)) = self.pictures.get(&p.name) else {
            return all;
        };
        let place = Place::new(p);
        if (text.height - place.height()).abs() > 20.0 {
            return all;
        }
        let part = place.inner(&trusted(seen, &p.rect, view));
        let sharp = view.sharpness() * place.scale * 0.6;
        let (wide, high) = (part.width(), part.height());
        if wide <= 0.0 || high <= 0.0 {
            return None;
        }
        let steps = |n: u8| (0..=n).map(move |i| f32::from(i) / f32::from(n) * 0.98 + 0.01);
        let new = |b: &f32| {
            steps(8).any(|a| {
                let (x, y) = (part.x0 + wide * a, part.y0 + high * b);
                let mut read = text.read.iter();
                !read.any(|r| r.sharp >= sharp && r.rect.contains(x, y))
            })
        };
        let first = steps(32).find(new)?;
        let last = steps(32).filter(new).max_by(f32::total_cmp)?;
        // The next step was read; what is between them may not be.
        let mut band = Rect::new(
            part.x0,
            part.y0 + high * (first - 1.0 / 32.0),
            part.x1,
            part.y0 + high * (last + 1.0 / 32.0),
        );
        // A line that was cut off there is read again from its beginning.
        for f in text.found.iter().filter(|f| f.cut) {
            let l = &f.line.rect;
            if l.overlap_x(&band) > 0.0 && l.overlap_y(&band) > 0.0 {
                band.y0 = band.y0.min(l.y0);
                band.y1 = band.y1.max(l.y1);
            }
        }
        let band = place.outer(&band);
        let room = edge(view) + 24.0;
        Some(((band.y0 - room).max(seen.y0), (band.y1 + room).min(seen.y1)))
    }

    /// Takes in what was read in `part`, lines in CSS pixels of the view.
    pub fn merge(&mut self, view: &View, part: &Part, lines: Vec<Line>) {
        self.clock += 1;
        let clock = self.clock;
        let mut by_picture: HashMap<usize, Vec<Found>> = HashMap::new();
        for line in lines {
            let (x, y) = middle(&line.rect);
            // Text over a seam belongs to the picture its middle is on.
            let on = view.pictures.iter().rposition(|p| p.rect.contains(x, y));
            let Some(on) = on else { continue };
            // The page's own buttons do not belong to what it draws.
            let button = |b: &Rect| b.contains(x, y);
            if is_fixed(&view.pictures[on].name) && view.bars.iter().any(button) {
                continue;
            }
            let near = line.size() * 0.35 + 2.0;
            let inside = |y: f32| view.pictures[on].rect.y0 < y && y < view.pictures[on].rect.y1;
            let cut = (part.rect.y0 <= 0.5 && line.rect.y0 < near)
                || (inside(part.rect.y0 - 0.5) && line.rect.y0 < part.rect.y0 + near)
                || (inside(part.rect.y1 + 0.5) && line.rect.y1 > part.rect.y1 - near)
                || (part.rect.x0 <= 0.5 && line.rect.x0 < near)
                || (part.rect.y1 >= view.height - 0.5 && line.rect.y1 > view.height - near)
                || (part.rect.x1 >= view.width - 0.5 && line.rect.x1 > view.width - near);
            by_picture.entry(on).or_default().push(Found { line, cut });
        }
        for (n, p) in view.pictures.iter().enumerate() {
            let Some(seen) = p.seen(&part.rect) else {
                continue;
            };
            let place = Place::new(p);
            let (used, text) = self.pictures.entry(p.name.clone()).or_default();
            *used = clock;
            if (text.height - place.height()).abs() > 20.0 {
                *text = PictureText {
                    height: place.height(),
                    ..Default::default()
                };
            }
            let sure = place.inner(&trusted(&seen, &p.rect, view));
            let new: Vec<Found> = by_picture
                .remove(&n)
                .unwrap_or_default()
                .into_iter()
                .map(|f| Found {
                    line: place.line_in(f.line),
                    cut: f.cut,
                })
                .collect();
            let covers = |a: &Rect, b: &Rect| {
                a.overlap_x(b) * a.overlap_y(b) > 0.3 * a.area().min(b.area()).max(1.0)
            };
            text.found.retain(|old| {
                let r = &old.line.rect;
                let (x, y) = middle(r);
                let whole =
                    r.x0 >= sure.x0 && r.y0 >= sure.y0 && r.x1 <= sure.x1 && r.y1 <= sure.y1;
                let read_again = whole || (old.cut && sure.contains(x, y));
                !read_again
                    && !new
                        .iter()
                        .any(|f| (!f.cut || old.cut) && covers(&f.line.rect, r))
            });
            for f in new {
                if !f.cut
                    || !text
                        .found
                        .iter()
                        .any(|o| covers(&o.line.rect, &f.line.rect))
                {
                    text.found.push(f);
                }
            }
            text.read.retain(|r| {
                !(r.rect.x0 >= sure.x0
                    && r.rect.y0 >= sure.y0
                    && r.rect.x1 <= sure.x1
                    && r.rect.y1 <= sure.y1)
            });
            text.read.push(Read {
                rect: sure,
                sharp: view.sharpness() * place.scale,
            });
        }
        if self.pictures.len() > KEPT {
            let mut ages: Vec<u64> = self.pictures.values().map(|p| p.0).collect();
            ages.sort_unstable();
            let oldest = ages[ages.len() - KEPT * 3 / 4];
            self.pictures.retain(|_, p| p.0 >= oldest);
        }
    }

    /// The text on the screen, in CSS pixels of the view.
    pub fn bubbles(
        &self,
        view: &View,
        lang: Lang,
        direction: Direction,
        korean_space: KoreanSpace<'_>,
    ) -> Vec<Bubble> {
        let mut lines = Vec::new();
        for p in &view.pictures {
            let Some((_, text)) = self.pictures.get(&p.name) else {
                continue;
            };
            let place = Place::new(p);
            if (text.height - place.height()).abs() > 20.0 {
                continue;
            }
            // Some room outside, so that a bubble keeps its text at the edge.
            let near = view.height * 0.5;
            lines.extend(
                text.found
                    .iter()
                    .map(|f| place.line_out(&f.line))
                    .filter(|l| l.rect.y1 > -near && l.rect.y0 < view.height + near),
            );
        }
        let mut found = bubbles(&lines, lang, direction, &[], korean_space);
        found.retain(|b| {
            b.rect
                .overlap_x(&Rect::new(0.0, 0.0, view.width, view.height))
                > 0.0
                && b.rect.y1 > 0.0
                && b.rect.y0 < view.height
        });
        found
    }
}

fn middle(r: &Rect) -> (f32, f32) {
    ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)
}

fn shared(a: &Rect, b: &Rect) -> Option<Rect> {
    let r = Rect::new(
        a.x0.max(b.x0),
        a.y0.max(b.y0),
        a.x1.min(b.x1),
        a.y1.min(b.y1),
    );
    (r.x1 > r.x0 && r.y1 > r.y0).then_some(r)
}

/// As much of the page when it is zoomed.
fn edge(view: &View) -> f32 {
    (view.height * 0.03).clamp(12.0, 40.0) * view.zoom.max(1.0)
}

/// Text next to the edge of the view may be cut off: that strip is not taken
/// as read. The picture's own edges are fine.
fn trusted(seen: &Rect, picture: &Rect, view: &View) -> Rect {
    let edge = edge(view);
    let inset = |at_picture: bool| if at_picture { 0.0 } else { edge };
    Rect::new(
        seen.x0 + inset(seen.x0 <= picture.x0 + 0.5),
        seen.y0 + inset(seen.y0 <= picture.y0 + 0.5),
        seen.x1 - inset(seen.x1 >= picture.x1 - 0.5),
        seen.y1 - inset(seen.y1 >= picture.y1 - 0.5),
    )
}

/// Between a picture's place in the view and its own units.
struct Place {
    rect: Rect,
    /// CSS pixels for one unit.
    scale: f32,
}

impl Place {
    fn new(p: &Picture) -> Self {
        Self {
            rect: p.rect,
            scale: p.rect.width().max(1.0) / UNITS,
        }
    }

    fn height(&self) -> f32 {
        self.rect.height() / self.scale
    }

    fn inner(&self, r: &Rect) -> Rect {
        let r = r.shifted(-self.rect.x0, -self.rect.y0);
        scaled(&r, 1.0 / self.scale)
    }

    fn outer(&self, r: &Rect) -> Rect {
        scaled(r, self.scale).shifted(self.rect.x0, self.rect.y0)
    }

    fn line_in(&self, mut line: Line) -> Line {
        line.rect = self.inner(&line.rect);
        for c in &mut line.chars {
            c.rect = self.inner(&c.rect);
        }
        line
    }

    fn line_out(&self, line: &Line) -> Line {
        let mut line = line.clone();
        line.rect = self.outer(&line.rect);
        for c in &mut line.chars {
            c.rect = self.outer(&c.rect);
        }
        line
    }
}

fn scaled(r: &Rect, by: f32) -> Rect {
    Rect::new(r.x0 * by, r.y0 * by, r.x1 * by, r.y1 * by)
}

/// A bar over the whole width leaves less of a picture that the page draws.
fn shown(name: &str, rect: &Rect, bars: &[Rect]) -> (f32, f32) {
    let (mut y0, mut y1) = (rect.y0, rect.y1);
    if is_fixed(name) {
        for b in bars {
            if b.overlap_x(rect) < rect.width() * 0.6 || b.height() > rect.height() * 0.3 {
                continue;
            }
            if b.y0 <= y0 + 2.0 {
                y0 = y0.max(b.y1);
            } else if b.y1 >= y1 - 2.0 {
                y1 = y1.min(b.y0);
            }
        }
    }
    (y0, y1)
}

/// Lines read in a captured part, in CSS pixels of the view. `width` is the
/// captured picture's.
pub fn lines_on_page(mut lines: Vec<Line>, part: &Part, width: u32) -> Vec<Line> {
    let by = part.rect.width() / width.max(1) as f32;
    for line in &mut lines {
        line.rect = scaled(&line.rect, by).shifted(part.rect.x0, part.rect.y0);
        for c in &mut line.chars {
            c.rect = scaled(&c.rect, by).shifted(part.rect.x0, part.rect.y0);
        }
    }
    lines
}

// -------------------------------------------------------------- addresses

/// Pages may lead to websites only, never to apps or files.
pub fn allowed(url: &str) -> bool {
    host(url).is_some()
}

/// Why a page did not load.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    Certificate,
    NoSuchSite,
    Offline,
    Slow,
    Silent,
}

impl Trouble {
    pub fn text(self) -> &'static str {
        match self {
            Trouble::Certificate => {
                "This site’s security certificate is not valid, so someone else could be answering in its place. 夜读 did not open it."
            }
            Trouble::NoSuchSite => {
                "There is no site at this address. Check the spelling and your connection."
            }
            Trouble::Offline => "This computer is not connected to the internet.",
            Trouble::Slow => "The site took too long to answer.",
            Trouble::Silent => "The site did not answer.",
        }
    }
}

/// The address of the page for computers, where the one for phones is of no
/// use: Bilibili's draws a chapter into one canvas that never says where it
/// is, and asks for the app.
pub fn desktop_page(url: &str) -> Option<String> {
    if host(url)? != "manga.bilibili.com" {
        return None;
    }
    let path = url.split(['?', '#']).next()?.split('/').skip(3);
    let mut path = path.skip_while(|p| *p == "m").filter(|p| !p.is_empty());
    let (comic, chapter) = (path.next()?, path.next()?);
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let is_chapter = number(comic.strip_prefix("mc")?) && number(chapter);
    (is_chapter && path.next().is_none())
        .then(|| format!("https://manga.bilibili.com/{comic}/{chapter}"))
}

/// The part of an address that says whose page it is.
pub fn host(url: &str) -> Option<&str> {
    let start = url.get(..8).map(str::to_ascii_lowercase)?;
    let rest = if start == "https://" {
        &url[8..]
    } else if start.starts_with("http://") {
        &url[7..]
    } else {
        return None;
    };
    let site = rest.split(['/', '?', '#', '\\']).next()?;
    let site = site.rsplit('@').next()?;
    let name = if site.starts_with('[') {
        site.split_inclusive(']').next()?
    } else {
        site.split(':').next()?
    };
    (!name.is_empty()).then_some(name)
}

/// Scheme and host, as browsers name who data belongs to.
pub fn origin(url: &str) -> String {
    let parts: Vec<&str> = url.splitn(4, '/').take(3).collect();
    parts.join("/")
}

/// The name a site's language and data are kept under.
pub fn site(url: &str) -> Option<String> {
    let host = host(url)?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    Some(host.to_owned())
}

/// Where the address bar leads: an address, or a search for what was typed.
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    if allowed(typed) {
        return Some(typed.to_owned());
    }
    let first = typed.split(['/', '?', '#']).next().unwrap_or_default();
    let (name, port) = first.split_once(':').unwrap_or((first, ""));
    let ending = name.rsplit('.').next().unwrap_or_default();
    let is_site = !typed.contains(char::is_whitespace)
        && !typed.contains('@')
        && port.bytes().all(|b| b.is_ascii_digit())
        && !name.starts_with('.')
        && !name.contains("..")
        && (name == "localhost"
            || (name.contains('.')
                && ending.len() >= 2
                && !ending.bytes().all(|b| b.is_ascii_digit())
                || name.split('.').count() == 4
                    && name.split('.').all(|n| n.parse::<u8>().is_ok())));
    if is_site {
        return Some(format!("https://{typed}"));
    }
    let mut url = String::from("https://www.bing.com/search?q=");
    encode(typed, &mut url);
    Some(url)
}

/// Adds words to an address.
pub(crate) fn encode(words: &str, url: &mut String) {
    for b in words.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            url.push(char::from(b));
        } else {
            use std::fmt::Write as _;
            let _ = write!(url, "%{b:02X}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bubbles::korean_space_always;
    use crate::drawn::Drawn;

    fn line(text: &str, x: f32, y: f32) -> Line {
        let mut chars = Vec::new();
        for (i, (at, c)) in text.char_indices().enumerate() {
            let left = x + i as f32 * 20.0;
            chars.push(CharBox {
                start: at as u32,
                end: (at + c.len_utf8()) as u32,
                rect: Rect::new(left, y, left + 20.0, y + 20.0),
            });
        }
        Line {
            text: text.into(),
            rect: Rect::new(x, y, x + chars.len() as f32 * 20.0, y + 20.0),
            vertical: false,
            score: 0.9,
            chars,
        }
    }

    /// Two slices of a strip, the first `up` pixels above the view.
    fn view(up: f32) -> View {
        let slice = |name: &str, y: f32| Picture {
            name: format!("https://x.example/{name}"),
            rect: Rect::new(100.0, y - up, 900.0, y - up + 1000.0),
            shown: (y - up, y - up + 1000.0),
        };
        View {
            width: 1000.0,
            height: 800.0,
            density: 1.0,
            zoom: 1.0,
            fresh: false,
            pictures: vec![slice("1", 0.0), slice("2", 1000.0)],
            bars: Vec::new(),
        }
    }

    fn texts(all: &WebText, view: &View) -> Vec<String> {
        all.bubbles(view, Lang::Zh, Direction::LeftToRight, &korean_space_always)
            .into_iter()
            .map(|b| b.text)
            .collect()
    }

    #[test]
    fn text_stays_at_its_place_in_the_strip() {
        let mut all = WebText::default();
        let top = view(0.0);
        let parts = all.parts(&top);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].rect, Rect::new(100.0, 0.0, 900.0, 800.0));
        // The second line is cut off at the bottom.
        all.merge(
            &top,
            &parts[0],
            vec![line("你好世界", 200.0, 300.0), line("半丁", 200.0, 779.0)],
        );
        assert!(all.parts(&top).is_empty());
        assert_eq!(texts(&all, &top), ["你好世界", "半丁"]);

        // Further down it is whole, and one bubble goes over the seam.
        let down = view(400.0);
        let parts = all.parts(&down);
        // Only what came into view, from above the line that was cut off.
        assert_eq!(parts.len(), 1);
        assert_eq!((parts[0].rect.x0, parts[0].rect.y1), (100.0, 800.0));
        assert!((250.0..=355.0).contains(&parts[0].rect.y0), "{parts:?}");
        let read = vec![
            line("今天天气", 200.0, 380.0),
            line("我们一起", 500.0, 578.0),
            line("出去玩吧", 500.0, 602.0),
        ];
        all.merge(&down, &parts[0], read);
        assert_eq!(texts(&all, &down), ["今天天气", "我们一起出去玩吧"]);
        assert!(all.parts(&down).is_empty());
        // Back up nothing is read again, and both are there.
        assert!(all.parts(&top).is_empty());
        assert_eq!(texts(&all, &top), ["你好世界", "今天天气"]);

        // The same text after the window became smaller.
        let mut small = view(0.0);
        for p in &mut small.pictures {
            p.rect = scaled(&p.rect, 0.5);
            p.shown = (p.rect.y0, p.rect.y1);
        }
        assert!(texts(&all, &small).contains(&"你好世界".to_owned()));
    }

    #[test]
    fn what_a_page_draws_keeps_its_text_while_it_is_dragged() {
        // A long page of grey boxes, seen through a canvas under a bar.
        let (wide, high) = (400usize, 4000usize);
        let mut long = vec![255u8; wide * high * 4];
        for n in 0..900 {
            let (x, y) = (n * 7919 % (wide - 40), n * 104_729 % (high - 24));
            for y in y..y + 6 + n % 17 {
                long[(y * wide + x) * 4..(y * wide + x + 12 + n % 28) * 4].fill((n % 190) as u8);
            }
        }
        let sent = r#"{"k":"view","w":400,"h":800,"d":1,"pics":[["*~a/1/400x800",0,0,400,800]],"bars":[[0,0,400,50],[300,760,400,790]]}"#;
        let Some(Message::View(raw)) = message(sent) else {
            panic!()
        };
        let (mut all, mut drawn) = (WebText::default(), Drawn::default());
        let mut at = |y: usize| {
            let mut screen = long[y * wide * 4..(y + 800) * wide * 4].to_vec();
            screen[..50 * wide * 4].fill(30);
            drawn.told(&raw);
            drawn.look(&screen, wide as u32, 800)
        };
        let top = at(1000);
        let part = all.parts(&top)[0];
        assert_eq!((part.rect.y0, part.rect.y1), (50.0, 800.0));
        let read = vec![line("你好世界", 100.0, 600.0), line("按钮", 310.0, 765.0)];
        all.merge(&top, &part, read);
        assert_eq!(texts(&all, &top), ["你好世界"]);
        // Dragged on: only what is new, and the text moved along.
        let down = at(1400);
        let part = all.parts(&down)[0];
        assert!(part.rect.y0 > 250.0 && part.rect.y1 == 800.0, "{part:?}");
        all.merge(&down, &part, vec![line("再见", 100.0, 700.0)]);
        let found = all.bubbles(
            &down,
            Lang::Zh,
            Direction::LeftToRight,
            &korean_space_always,
        );
        assert!((found[0].rect.y0 - 200.0).abs() < 1.0, "{found:?}");
        // And back again nothing at all is read.
        for y in [1000, 1123, 1400] {
            assert!(all.parts(&at(y)).is_empty(), "{y}");
        }
    }

    #[test]
    fn a_long_column_that_was_cut_off_is_read_from_its_top() {
        let mut all = WebText::default();
        let top = view(0.0);
        let part = all.parts(&top)[0];
        let column = |y1: f32| Line {
            vertical: true,
            rect: Rect::new(200.0, 600.0, 220.0, y1),
            ..line("今日は長い一日だった", 200.0, 600.0)
        };
        all.merge(&top, &part, vec![column(799.0)]);
        let down = view(300.0);
        let part = all.parts(&down)[0];
        assert!((200.0..300.0).contains(&part.rect.y0), "{part:?}");
        // What the upper edge of the part cuts does not replace a whole line.
        let whole = line("全部看得见", 400.0, 400.0);
        all.merge(&down, &part, vec![whole, column(850.0)]);
        assert_eq!(
            all.pictures
                .values()
                .map(|p| p.1.found.len())
                .sum::<usize>(),
            2
        );
    }

    #[test]
    fn a_drawn_picture_is_read_again_when_it_may_have_changed() {
        let mut all = WebText::default();
        let mut page = view(0.0);
        page.pictures.truncate(1);
        page.pictures[0].name = "*abc/1/800x1000".into();
        let part = all.parts(&page)[0];
        all.merge(&page, &part, vec![line("第一页的字", 200.0, 300.0)]);
        assert!(all.parts(&page).is_empty());
        page.pictures[0].name += "#2";
        assert_eq!(all.parts(&page), [part]);
        all.merge(&page, &part, vec![line("第二页", 200.0, 300.0)]);
        assert_eq!(texts(&all, &page), ["第二页"]);
        assert!(!WebText::lasts(&page.pictures[0].name));
    }

    #[test]
    fn chapters_open_as_on_a_computer() {
        let page = Some("https://manga.bilibili.com/mc24442/209069".to_owned());
        for url in [
            "https://manga.bilibili.com/m/mc24442/209069?from=x",
            "https://manga.bilibili.com/mc24442/209069",
        ] {
            assert_eq!(desktop_page(url), page);
        }
        for url in [
            "https://manga.bilibili.com/m/detail/mc24442",
            "https://manga.bilibili.com/mc24442",
            "https://manga.bilibili.com.example/mc1/2",
            "https://example.com/mc1/2",
        ] {
            assert_eq!(desktop_page(url), None);
        }
    }

    #[test]
    fn only_messages_of_the_script_count() {
        assert_eq!(
            message(r#"{"k":"moved","s":true}"#),
            Some(Message::Moved(true))
        );
        for bad in [
            "",
            "[]",
            r#"{"k":"open","path":"C:/x"}"#,
            r#"{"k":"point","x":1e99,"y":0,"m":0}"#,
            r#"{"k":"point","x":"1","y":0,"m":0}"#,
            r#"{"k":"view","w":0,"h":0,"d":1,"pics":[]}"#,
            r#"{"k":"keys","m":2,"key":"o"}"#,
            r#"{"k":"text","x":1,"y":1,"t":"你好","b":[[0,0,9,9]],"v":false}"#,
        ] {
            assert_eq!(message(bad), None, "{bad}");
        }
        let long = format!(r#"{{"k":"left"{}}}"#, " ".repeat(300 << 10));
        assert_eq!(message(&long), None);
        let text = r#"{"k":"text","x":25,"y":5,"t":"去北京","b":[[0,0,20,20],[20,0,40,20],[0,30,20,50]],"v":false}"#;
        let Some(Message::Text(bubble, at)) = message(text) else {
            panic!()
        };
        assert_eq!(at, 3);
        // One rectangle on each of the two rows.
        assert_eq!(bubble.rects(3..9).len(), 2);
    }

    #[test]
    fn the_address_bar_tells_addresses_from_searches() {
        let to = |typed| address(typed).unwrap_or_default();
        assert_eq!(
            to("manga.bilibili.com/mc24442"),
            "https://manga.bilibili.com/mc24442"
        );
        assert_eq!(to("http://a.example/x"), "http://a.example/x");
        assert_eq!(to("127.0.0.1:8080/a"), "https://127.0.0.1:8080/a");
        assert_eq!(
            to("漫画 免费"),
            "https://www.bing.com/search?q=%E6%BC%AB%E7%94%BB%20%E5%85%8D%E8%B4%B9"
        );
        for search in [
            "file:///c:/x",
            "javascript:alert(1)",
            "bilibili://a",
            "3.14",
            "a..b",
        ] {
            assert!(to(search).starts_with("https://www.bing.com/"), "{search}");
        }
        assert_eq!(address("  "), None);
        assert_eq!(
            host("https://bank.example@evil.example:443/a"),
            Some("evil.example")
        );
        assert_eq!(
            host("https://evil.example\\@bank.example/"),
            Some("evil.example")
        );
        assert_eq!(
            site("https://WWW.Example.com/a").as_deref(),
            Some("example.com")
        );
        for no in [
            "intent://x",
            "about:blank",
            "data:text/html,x",
            "https://",
            "漫画漫画漫画",
        ] {
            assert!(!allowed(no), "{no}");
        }
    }
}
