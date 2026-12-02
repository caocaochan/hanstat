//! The mascot: a small pixel musician who lives in the lower right corner (or
//! wherever it is dragged), says something encouraging when clicked, and says
//! the cheer when the reader sees today's goal met. In the reader it is out
//! of sight until then, and can't be clicked, unless it is to stay there too.
//!
//! Between "Night starts at" and "Night ends at" (18:00 to 06:00 by default)
//! it has a book and a bag of fireflies (囊萤夜读) in place of its instrument,
//! and more fireflies around it.
//!
//! Its pictures are a row per expression ([`Row`]) of [`FRAMES`] frames:
//! - Design 1: `sheet.png` and `night.png`, with male lines (Citrus).
//! - Design 2: `konghou-day.png` and `konghou-night.png`, with female lines (MascotFemale).
//! - Design 3: `jian-day.png` and `jian-night.png`, with male lines.
//! - Design 4: `fan-day.png` and `fan-night.png`, with male lines.
//! - Design 5: `spear-day.png` and `spear-night.png`, with male lines.
//! - Design 6: `guqin-day.png` and `guqin-night.png`, with female lines.
//! - Design 7: `archer-day.png` and `archer-night.png`, with female lines.
//! - Design 8–11: white-haired Wang Lin (`仙逆`) variants (`wanglin-classic`,
//!   `wanglin-ascendant`, `wanglin-demon`, `wanglin-purple`), with male lines
//!   plus five exclusive Citrus-voiced quotes.

use crate::palette;
use crate::reader::{GoalCheer, MascotLine, Voice, clip_secs, say_clip, say_file};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2,
    vec2,
};
use hanstat::settings::MascotDesign;
use std::sync::Arc;
use std::time::Duration;

/// One frame, in sprite pixels.
const W: usize = 70;
const H: usize = 78;
/// Frames in a row: one sway of hair and robes.
const FRAMES: usize = 12;

/// Cropped bounds of Frame 0 used for the compact settings thumbnail picker.
const THUMB_X: usize = 4;
const THUMB_Y: usize = 5;
const THUMB_W: usize = 62;
const THUMB_H: usize = 71;

/// Sprite sheets by design, and by day and night.
fn sheet_bytes(design: MascotDesign, night: bool) -> &'static [u8] {
    match (design, night) {
        (MascotDesign::Design1, false) => include_bytes!("../assets/mascot/sheet.png"),
        (MascotDesign::Design1, true) => include_bytes!("../assets/mascot/night.png"),
        (MascotDesign::Design2, false) => include_bytes!("../assets/mascot/konghou-day.png"),
        (MascotDesign::Design2, true) => include_bytes!("../assets/mascot/konghou-night.png"),
        (MascotDesign::Design3, false) => include_bytes!("../assets/mascot/jian-day.png"),
        (MascotDesign::Design3, true) => include_bytes!("../assets/mascot/jian-night.png"),
        (MascotDesign::Design4, false) => include_bytes!("../assets/mascot/fan-day.png"),
        (MascotDesign::Design4, true) => include_bytes!("../assets/mascot/fan-night.png"),
        (MascotDesign::Design5, false) => include_bytes!("../assets/mascot/spear-day.png"),
        (MascotDesign::Design5, true) => include_bytes!("../assets/mascot/spear-night.png"),
        (MascotDesign::Design6, false) => include_bytes!("../assets/mascot/guqin-day.png"),
        (MascotDesign::Design6, true) => include_bytes!("../assets/mascot/guqin-night.png"),
        (MascotDesign::Design7, false) => include_bytes!("../assets/mascot/archer-day.png"),
        (MascotDesign::Design7, true) => include_bytes!("../assets/mascot/archer-night.png"),
        (MascotDesign::Design8, false) => {
            include_bytes!("../assets/mascot/wanglin-classic-day.png")
        }
        (MascotDesign::Design8, true) => {
            include_bytes!("../assets/mascot/wanglin-classic-night.png")
        }
        (MascotDesign::Design9, false) => {
            include_bytes!("../assets/mascot/wanglin-ascendant-day.png")
        }
        (MascotDesign::Design9, true) => {
            include_bytes!("../assets/mascot/wanglin-ascendant-night.png")
        }
        (MascotDesign::Design10, false) => include_bytes!("../assets/mascot/wanglin-demon-day.png"),
        (MascotDesign::Design10, true) => {
            include_bytes!("../assets/mascot/wanglin-demon-night.png")
        }
        (MascotDesign::Design11, false) => {
            include_bytes!("../assets/mascot/wanglin-purple-day.png")
        }
        (MascotDesign::Design11, true) => {
            include_bytes!("../assets/mascot/wanglin-purple-night.png")
        }
    }
}

const DAY: f64 = 86_400.0;
/// Changes halfway through a hop, and the fireflies come up after it.
const TURN: f64 = 0.4;
const RISE: f64 = 1.6;
/// How often the fireflies move.
const FLY_FPS: f64 = 8.0;

/// The sheet's rows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Idle = 0,
    Blink = 1,
    /// Three mouths, closed to open.
    Talk = 2,
    /// Three mouths, arms up.
    Cheer = 5,
    Flute = 8,
}
const ROWS: usize = 9;

macro_rules! day_lines {
    ($prefix:literal) => {
        &[
            (
                "加油！",
                include_bytes!(concat!($prefix, "01.opus")) as &[u8],
            ),
            (
                "你真棒！",
                include_bytes!(concat!($prefix, "02.opus")) as &[u8],
            ),
            (
                "再读一页吧！",
                include_bytes!(concat!($prefix, "03.opus")) as &[u8],
            ),
            (
                "坚持就是胜利！",
                include_bytes!(concat!($prefix, "04.opus")) as &[u8],
            ),
            (
                "慢慢来，别着急。",
                include_bytes!(concat!($prefix, "05.opus")) as &[u8],
            ),
            (
                "今天也要加油哦！",
                include_bytes!(concat!($prefix, "06.opus")) as &[u8],
            ),
            (
                "你比昨天更厉害了！",
                include_bytes!(concat!($prefix, "07.opus")) as &[u8],
            ),
            (
                "我相信你！",
                include_bytes!(concat!($prefix, "08.opus")) as &[u8],
            ),
            (
                "别放弃，你可以的！",
                include_bytes!(concat!($prefix, "09.opus")) as &[u8],
            ),
            (
                "你越来越厉害了！",
                include_bytes!(concat!($prefix, "10.opus")) as &[u8],
            ),
            (
                "每天进步一点点！",
                include_bytes!(concat!($prefix, "11.opus")) as &[u8],
            ),
            (
                "认真读书的你最好看！",
                include_bytes!(concat!($prefix, "12.opus")) as &[u8],
            ),
            (
                "累了就休息一下吧。",
                include_bytes!(concat!($prefix, "13.opus")) as &[u8],
            ),
            (
                "不认识的字，慢慢学。",
                include_bytes!(concat!($prefix, "14.opus")) as &[u8],
            ),
            (
                "哇，太厉害了吧！",
                include_bytes!(concat!($prefix, "15.opus")) as &[u8],
            ),
            (
                "有我陪着你呢。",
                include_bytes!(concat!($prefix, "16.opus")) as &[u8],
            ),
            (
                "我们一起读书吧！",
                include_bytes!(concat!($prefix, "17.opus")) as &[u8],
            ),
            (
                "好样的，继续！",
                include_bytes!(concat!($prefix, "18.opus")) as &[u8],
            ),
            (
                "千里之行，始于足下。",
                include_bytes!(concat!($prefix, "19.opus")) as &[u8],
            ),
            (
                "熟能生巧，加油哦！",
                include_bytes!(concat!($prefix, "20.opus")) as &[u8],
            ),
            (
                "天天就是天天！",
                include_bytes!(concat!($prefix, "21.opus")) as &[u8],
            ),
        ]
    };
}

macro_rules! night_lines {
    ($prefix:literal) => {
        &[
            (
                "今晚夜色真美，正好读书。",
                include_bytes!(concat!($prefix, "22.opus")) as &[u8],
            ),
            (
                "萤火虫来陪你读书了！",
                include_bytes!(concat!($prefix, "23.opus")) as &[u8],
            ),
            (
                "借着萤火，再读一章吧。",
                include_bytes!(concat!($prefix, "24.opus")) as &[u8],
            ),
            (
                "夜里读书，别有一番滋味。",
                include_bytes!(concat!($prefix, "25.opus")) as &[u8],
            ),
            (
                "别读太晚，早点休息哦。",
                include_bytes!(concat!($prefix, "26.opus")) as &[u8],
            ),
        ]
    };
}

/// What the mascot says when clicked, each with its clip (at most 3 s).
pub(crate) static LINES: &[(&str, &[u8])] = day_lines!("../assets/mascot/line-");

/// What the mascot says at night only. There, every other line or so is one of these.
pub(crate) static NIGHT_LINES: &[(&str, &[u8])] = night_lines!("../assets/mascot/line-");

/// Female voice clips, read by MascotFemale.
static FEMALE_LINES: &[(&str, &[u8])] = day_lines!("../assets/mascot/female/line-");
static FEMALE_NIGHT_LINES: &[(&str, &[u8])] = night_lines!("../assets/mascot/female/line-");

/// Five famous quotes exclusive to the Wang Lin (`仙逆`) mascots, read by Citrus.
pub(crate) static WANGLIN_LINES: &[(&str, &[u8])] = &[
    (
        "顺为凡，逆则仙，只在心中一念间。",
        include_bytes!("../assets/mascot/wanglin/line-01.opus"),
    ),
    (
        "我辈修士，何惜一战！",
        include_bytes!("../assets/mascot/wanglin/line-02.opus"),
    ),
    (
        "不要动，我带你去杀人。",
        include_bytes!("../assets/mascot/wanglin/line-03.opus"),
    ),
    (
        "三息内，还留在此地者，斩！",
        include_bytes!("../assets/mascot/wanglin/line-04.opus"),
    ),
    (
        "求的是一颗逆心，修的是一根逆骨！",
        include_bytes!("../assets/mascot/wanglin/line-05.opus"),
    ),
];

fn is_wanglin(design: MascotDesign) -> bool {
    matches!(
        design,
        MascotDesign::Design8
            | MascotDesign::Design9
            | MascotDesign::Design10
            | MascotDesign::Design11
    )
}

/// Line `i` of day lines, night lines, and (for Wang Lin) exclusive quotes.
fn line(design: MascotDesign, i: usize) -> (&'static str, &'static [u8]) {
    let (day, night) = match design {
        MascotDesign::Design1
        | MascotDesign::Design3
        | MascotDesign::Design4
        | MascotDesign::Design5
        | MascotDesign::Design8
        | MascotDesign::Design9
        | MascotDesign::Design10
        | MascotDesign::Design11 => (LINES, NIGHT_LINES),
        MascotDesign::Design2 | MascotDesign::Design6 | MascotDesign::Design7 => {
            (FEMALE_LINES, FEMALE_NIGHT_LINES)
        }
    };
    let exclusive: &[(&str, &[u8])] = if is_wanglin(design) {
        WANGLIN_LINES
    } else {
        &[]
    };
    day.iter()
        .chain(night)
        .chain(exclusive)
        .nth(i)
        .copied()
        .unwrap_or(day[0])
}

/// He sways once every so many seconds, at this rate, and blinks between.
const CYCLE: f64 = 8.0;
const SWAY_FPS: f64 = 5.0;
const BLINKS: [f64; 2] = [4.2, 6.7];
const BLINK: f64 = 0.16;
/// How fast he moves while he speaks or plays.
const FAST_FPS: f64 = 10.0;
/// Left alone this long, he plays the flute (silently) for a while.
const FLUTE_AFTER: f64 = 120.0;
const FLUTE_FOR: f64 = 7.0;
/// The bubble stays this long after the voice.
const LINGER: f64 = 1.4;
/// He slides into the reader, and out of it, in this time.
const SLIDE: f64 = 0.35;

struct Speech {
    text: String,
    since: f64,
    /// When the voice has surely ended; moved up when it does.
    until: f64,
    voice: Option<Arc<Voice>>,
    /// Today's goal: he jumps, arms up.
    cheer: bool,
}

struct Art {
    design: MascotDesign,
    night: bool,
    texture: egui::TextureHandle,
    /// Where each frame isn't see-through.
    solid: Vec<bool>,
}

#[derive(Default)]
pub(crate) struct Mascot {
    art: Option<Art>,
    /// Cached Frame 0 thumbnails for each design, loaded on demand for the settings picker.
    previews: Option<[egui::TextureHandle; MascotDesign::ALL.len()]>,
    speech: Option<Speech>,
    /// Lines ([`line`]) not said yet in this round, the next one last:
    /// 0 = day lines, 1 = night lines, 2 = character-exclusive lines.
    bags: [Vec<usize>; 3],
    last: Option<usize>,
    seed: u64,
    /// While dragged: his corner from the pointer.
    grab: Option<Vec2>,
    /// When he was last touched or last played.
    quiet_since: Option<f64>,
    /// Whether he is as at night, and when he last started to change.
    night: Option<bool>,
    turned: Option<f64>,
    /// The user's own lines ([`crate::reader::MascotLine`]), each said by the
    /// mascots it was given to.
    custom: Vec<MascotLine>,
    /// Custom lines not said yet in this round, for this design, the next last.
    custom_bag: Vec<usize>,
    custom_bag_for: Option<MascotDesign>,
    last_custom: Option<usize>,
    /// When a mascot was last picked, by [`Mascot::shuffle`] or by hand.
    shuffled: Option<f64>,
}

/// A line to say: one of the mascot's own ([`line`]), or a custom one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    Own(usize),
    Custom(usize),
}

/// What [`Mascot::show`] did that has to be kept.
#[derive(Default, PartialEq, Debug)]
pub(crate) struct Shown {
    /// He was put here ([`hanstat::settings::Settings::mascot_pos`]).
    pub(crate) moved: Option<[f32; 2]>,
    /// He started a line this many seconds long.
    pub(crate) said: Option<f64>,
}

/// He is shown over a book.
#[derive(Clone, Copy)]
pub(crate) struct InReader {
    /// He stays; otherwise he only comes out to cheer.
    pub(crate) stays: bool,
    /// [`crate::reader::mascot_colors`]
    pub(crate) colors: [Color32; 4],
    /// [`crate::reader::dark_pages`]
    pub(crate) dark: bool,
}

/// Whether it is night `clock` seconds after midnight, from `dusk` until
/// `dawn` (always, if they are the same).
fn is_night(clock: f64, dusk: f64, dawn: f64) -> bool {
    dusk == dawn || (clock - dusk).rem_euclid(DAY) < (dawn - dusk).rem_euclid(DAY)
}

/// Seconds from then until night falls or ends.
fn until_change(clock: f64, dusk: f64, dawn: f64) -> f64 {
    if dusk == dawn {
        return DAY;
    }
    let at = if is_night(clock, dusk, dawn) {
        dawn
    } else {
        dusk
    };
    (at - clock).rem_euclid(DAY)
}

/// A time of day as `18:05`, from minutes after midnight.
pub(crate) fn clock_text(minutes: f64) -> String {
    let m = minutes.clamp(0.0, 1439.0).round() as u32;
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Minutes after midnight, from `18:05`, `18.05`, `1805` or `18`.
pub(crate) fn parse_clock(text: &str) -> Option<f64> {
    let text = text.trim().replace(['：', '.'], ":");
    let (h, m) = match text.split_once(':') {
        Some((h, m)) => (h, m),
        None if text.is_ascii() && (3..=4).contains(&text.len()) => text.split_at(text.len() - 2),
        None => (text.as_str(), "0"),
    };
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then(|| f64::from(h * 60 + m))
}

/// The sheet's pixels.
fn sheet(design: MascotDesign, night: bool) -> Result<egui::ColorImage, String> {
    let img =
        image::load_from_memory_with_format(sheet_bytes(design, night), image::ImageFormat::Png)
            .map_err(|e| e.to_string())?
            .to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

/// Frame 0 cropped neatly for the settings picker thumbnail.
fn preview_image(design: MascotDesign) -> Result<egui::ColorImage, String> {
    let img =
        image::load_from_memory_with_format(sheet_bytes(design, false), image::ImageFormat::Png)
            .map_err(|e| e.to_string())?
            .to_rgba8();
    let mut raw = Vec::with_capacity(THUMB_W * THUMB_H * 4);
    for y in THUMB_Y..THUMB_Y + THUMB_H {
        for x in THUMB_X..THUMB_X + THUMB_W {
            raw.extend_from_slice(&img.get_pixel(x as u32, y as u32).0);
        }
    }
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [THUMB_W, THUMB_H],
        &raw,
    ))
}

/// Physical pixels per sprite pixel: whole, so that they all look the same.
fn scale(pixels_per_point: f32) -> f32 {
    (2.0 * pixels_per_point).round().max(1.0)
}

/// Physical pixels per sprite pixel for the compact settings thumbnail: whole
/// so every sprite pixel stays crisp and undistorted on every DPI.
fn thumb_scale(pixels_per_point: f32) -> f32 {
    (0.9 * pixels_per_point).round().max(1.0)
}

/// His top left corner: `at` of the free room, or the lower right corner of
/// `home`. Always inside `area`.
fn place(area: Rect, home: Rect, size: Vec2, at: Option<[f32; 2]>) -> Pos2 {
    let room = (area.size() - size).max(Vec2::ZERO);
    let p = match at {
        Some([x, y]) if x.is_finite() && y.is_finite() => {
            area.min + room * vec2(x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
        }
        _ => home.max - size - vec2(4.0, 2.0),
    };
    p.clamp(area.min, area.min + room)
}

/// The shares of the free room that `p` is ([`place`] puts it back).
fn shares(area: Rect, size: Vec2, p: Pos2) -> [f32; 2] {
    let room = area.size() - size;
    let share = |d: f32, room: f32| {
        if room > 0.0 {
            (d / room).clamp(0.0, 1.0)
        } else {
            1.0
        }
    };
    [
        share(p.x - area.min.x, room.x),
        share(p.y - area.min.y, room.y),
    ]
}

/// The mouth (0 to 2) for a voice this loud.
fn mouth(level: f32) -> usize {
    match level {
        l if l < 0.2 => 0,
        l if l < 0.5 => 1,
        _ => 2,
    }
}

/// Idle `t` seconds in: row, frame, and how long it stays.
fn idle(t: f64) -> (Row, usize, f64) {
    let t = t.rem_euclid(CYCLE);
    let sway = FRAMES as f64 / SWAY_FPS;
    if t < sway {
        let f = (t * SWAY_FPS) as usize;
        let next = (f + 1) as f64 / SWAY_FPS;
        return (Row::Idle, f.min(FRAMES - 1), next - t);
    }
    for b in BLINKS {
        if t < b {
            return (Row::Idle, 0, b - t);
        }
        if t < b + BLINK {
            return (Row::Blink, 0, b + BLINK - t);
        }
    }
    (Row::Idle, 0, CYCLE - t)
}

impl Mascot {
    /// xorshift64
    fn random(&mut self) -> u64 {
        if self.seed == 0 {
            use std::hash::{BuildHasher, Hasher};
            let s = std::collections::hash_map::RandomState::new();
            self.seed = s.build_hasher().finish() | 1;
        }
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }

    /// The next line for `design`: each once per bag in a new order every
    /// round, never the same twice running. At night, heads or tails, one of
    /// the night's own; for Wang Lin, roughly one in three is an exclusive quote.
    fn next_line_for(&mut self, design: MascotDesign) -> usize {
        let own = if is_wanglin(design) && (self.random() >> 33).is_multiple_of(3) {
            2
        } else if self.night == Some(true) && (self.random() >> 33).is_multiple_of(2) {
            1
        } else {
            0
        };
        if self.bags[own].is_empty() {
            let day = LINES.len();
            let night_end = day + NIGHT_LINES.len();
            let mut bag: Vec<usize> = match own {
                1 => (day..night_end).collect(),
                2 => (night_end..night_end + WANGLIN_LINES.len()).collect(),
                _ => (0..day).collect(),
            };
            for i in (1..bag.len()).rev() {
                let j = (self.random() % (i as u64 + 1)) as usize;
                bag.swap(i, j);
            }
            if bag.last() == self.last.as_ref() {
                let n = bag.len();
                bag.swap(0, n - 1);
            }
            self.bags[own] = bag;
        }
        let i = self.bags[own].pop().unwrap_or(0);
        self.last = Some(i);
        i
    }

    /// The user's lines changed.
    pub(crate) fn set_custom(&mut self, lines: Vec<MascotLine>) {
        self.custom = lines;
        self.custom_bag.clear();
        self.custom_bag_for = None;
        self.last_custom = None;
    }

    /// The next line for `design`: when it was given custom lines, heads or
    /// tails one of those (each once per round, never the same twice
    /// running), else one of its own ([`Self::next_line_for`]).
    fn next_pick(&mut self, design: MascotDesign) -> Pick {
        let mine: Vec<usize> = (0..self.custom.len())
            .filter(|&i| self.custom[i].mascots.contains(&design))
            .collect();
        if mine.is_empty() || (self.random() >> 33).is_multiple_of(2) {
            return Pick::Own(self.next_line_for(design));
        }
        if self.custom_bag_for != Some(design) || self.custom_bag.is_empty() {
            let mut bag = mine;
            for i in (1..bag.len()).rev() {
                let j = (self.random() % (i as u64 + 1)) as usize;
                bag.swap(i, j);
            }
            if bag.last() == self.last_custom.as_ref() {
                let n = bag.len();
                bag.swap(0, n - 1);
            }
            self.custom_bag = bag;
            self.custom_bag_for = Some(design);
        }
        let i = self.custom_bag.pop().unwrap_or(0);
        self.last_custom = Some(i);
        Pick::Custom(i)
    }

    #[cfg(test)]
    fn next_line(&mut self) -> usize {
        self.next_line_for(MascotDesign::Design1)
    }

    /// Say a line; what was being said stops. Its seconds.
    fn say_line(&mut self, design: MascotDesign, now: f64) -> f64 {
        if let Some(v) = self.speech.take().and_then(|s| s.voice) {
            v.stop();
        }
        let (text, secs, voice) = match self.next_pick(design) {
            Pick::Own(i) => {
                let (text, clip) = line(design, i);
                (text.to_owned(), clip_secs(clip), say_clip(clip))
            }
            Pick::Custom(i) => {
                let l = &self.custom[i];
                (l.text.clone(), l.secs, say_file(l.clip()))
            }
        };
        self.speech = Some(Speech {
            text,
            since: now,
            until: now + secs + 0.6,
            voice: Some(voice),
            cheer: false,
        });
        self.quiet_since = Some(now);
        secs
    }

    /// Today's goal was met: the reader already plays its sound.
    pub(crate) fn cheer(&mut self, c: GoalCheer, now: f64) {
        self.hush();
        self.speech = Some(Speech {
            text: c.text,
            since: now,
            until: now + c.secs + 0.6,
            voice: c.voice,
            cheer: true,
        });
        self.quiet_since = Some(now);
    }

    /// Clickable sprite thumbnails for picking which mascot is shown in the
    /// settings menu. Returns `true` when the choice changed.
    pub(crate) fn picker(&mut self, ui: &mut egui::Ui, selected: &mut MascotDesign) -> bool {
        let now = *selected;
        match self.tiles(ui, egui::Role::RadioButton, |d| d == now) {
            Some(d) if d != now => {
                *selected = d;
                // A full turn for the one picked before the shuffle goes on.
                self.shuffled = Some(ui.input(|i| i.time));
                true
            }
            _ => false,
        }
    }

    /// The same thumbnails, any number chosen: a click adds or removes one.
    /// Returns `true` when `chosen` changed (kept in the designs' order).
    pub(crate) fn multi_picker(
        &mut self,
        ui: &mut egui::Ui,
        chosen: &mut Vec<MascotDesign>,
    ) -> bool {
        let Some(d) = self.tiles(ui, egui::Role::CheckBox, |d| chosen.contains(&d)) else {
            return false;
        };
        if chosen.contains(&d) {
            chosen.retain(|&c| c != d);
        } else {
            chosen.push(d);
            chosen.sort_by_key(|c| MascotDesign::ALL.iter().position(|a| a == c));
        }
        true
    }

    /// A thumbnail per design, those `is_selected` outlined: the one clicked.
    fn tiles(
        &mut self,
        ui: &mut egui::Ui,
        role: egui::Role,
        is_selected: impl Fn(MascotDesign) -> bool,
    ) -> Option<MascotDesign> {
        let previews = self.previews.get_or_insert_with(|| {
            let ctx = ui.ctx();
            MascotDesign::ALL.map(|d| {
                let img = preview_image(d).unwrap_or_else(|_| {
                    egui::ColorImage::filled([THUMB_W, THUMB_H], Color32::TRANSPARENT)
                });
                ctx.load_texture(
                    format!("mascot-thumb-{}", d.label()),
                    img,
                    egui::TextureOptions::NEAREST,
                )
            })
        });

        let ppp = ui.ctx().pixels_per_point();
        let px = thumb_scale(ppp) / ppp;
        let sprite_size = vec2(THUMB_W as f32, THUMB_H as f32) * px;
        let pad = vec2(4.0, 4.0);
        let tile_size = sprite_size + pad * 2.0;
        let enabled = ui.is_enabled();
        let f = palette::cat();
        let snap = |v: f32| (v * ppp).round() / ppp;
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let tint = if enabled {
            Color32::WHITE
        } else {
            Color32::from_white_alpha(120)
        };

        let mut clicked = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (i, d) in MascotDesign::ALL.into_iter().enumerate() {
                let is_selected = is_selected(d);
                let (rect, response) = ui.allocate_exact_size(tile_size, Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(role, enabled, is_selected, d.label())
                });
                if response.hovered() && enabled {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if response.clicked() {
                    clicked = Some(d);
                }

                let fill = if is_selected {
                    Color32::from_rgba_unmultiplied(f.mauve.r(), f.mauve.g(), f.mauve.b(), 36)
                } else if response.hovered() && enabled {
                    f.surface0
                } else {
                    Color32::TRANSPARENT
                };
                let stroke = if is_selected {
                    Stroke::new(1.5, f.mauve)
                } else if response.hovered() && enabled {
                    Stroke::new(1.0, f.surface2)
                } else {
                    Stroke::new(1.0, f.surface1)
                };
                let p = ui.painter();
                p.rect(
                    rect,
                    CornerRadius::same(8),
                    fill,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                let img_min = pos2(
                    snap(rect.center().x - sprite_size.x * 0.5),
                    snap(rect.center().y - sprite_size.y * 0.5),
                );
                let img_rect = Rect::from_min_size(img_min, sprite_size);
                p.image(previews[i].id(), img_rect, uv, tint);
            }
        });
        clicked
    }

    /// Switching between all the mascots at random: another one than
    /// `design` when it is time, first when the app starts, then every
    /// `every` minutes (0: never again), not while he speaks or is dragged.
    /// He comes in with a hop.
    pub(crate) fn shuffle(
        &mut self,
        ctx: &egui::Context,
        design: MascotDesign,
        every: u16,
    ) -> Option<MascotDesign> {
        let now = ctx.input(|i| i.time);
        if let Some(last) = self.shuffled {
            if every == 0 {
                return None;
            }
            let due = last + f64::from(every) * 60.0;
            if now < due {
                ctx.request_repaint_after(Duration::from_secs_f64(due - now));
                return None;
            }
        }
        // Speech and drags repaint when they end.
        if self.speech.is_some() || self.grab.is_some() {
            return None;
        }
        self.shuffled = Some(now);
        let others: Vec<_> = MascotDesign::ALL
            .into_iter()
            .filter(|&d| d != design)
            .collect();
        let next = others[(self.random() >> 33) as usize % others.len()];
        self.turned = Some(now);
        self.quiet_since = Some(now);
        ctx.request_repaint();
        Some(next)
    }

    /// Stop talking: he is out of sight. (The goal's sound is the reader's.)
    pub(crate) fn hush(&mut self) {
        if let Some(Speech {
            voice: Some(v),
            cheer: false,
            ..
        }) = self.speech.take()
        {
            v.stop();
        }
    }

    /// Draw the mascot over the window. `home`: where its own corner is (the
    /// window without its status bar); `at`: where it was put; `reader`: over a
    /// book; `clock`: seconds since local midnight; `dusk` and `dawn`: when
    /// night starts and ends, likewise; `design`: which mascot is shown.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        home: Rect,
        at: Option<[f32; 2]>,
        reader: Option<InReader>,
        clock: f64,
        dusk: f64,
        dawn: f64,
        design: MascotDesign,
    ) -> Shown {
        // Out of sight but for the goal.
        let hides = reader.is_some_and(|r| !r.stays);
        let mut shown = Shown::default();
        let (now, ppp) = (ctx.input(|i| i.time), ctx.pixels_per_point());
        if let Some(s) = &mut self.speech {
            if s.voice.as_ref().is_some_and(|v| v.done()) {
                s.until = s.until.min(now);
                s.voice = None;
            }
            if now > s.until + LINGER {
                self.speech = None;
                self.quiet_since = Some(now);
            }
        }
        if hides && !self.speech.as_ref().is_some_and(|s| s.cheer) {
            self.hush();
            self.grab = None;
            return shown;
        }
        // Day and night, changed between while it does nothing else.
        let dark = is_night(clock, dusk, dawn);
        let night = match self.night {
            None => dark,
            Some(n) if n == dark || self.speech.is_some() || self.grab.is_some() => n,
            Some(n) => {
                let since = *self
                    .turned
                    .insert(self.turned.filter(|t| now - t < TURN).unwrap_or(now));
                if now - since < TURN / 2.0 { n } else { dark }
            }
        };
        self.night = Some(night);
        if self
            .art
            .as_ref()
            .is_none_or(|a| a.design != design || a.night != night)
        {
            let Ok(img) = sheet(design, night) else {
                return shown;
            };
            let solid = img.pixels.iter().map(|p| p.a() > 0).collect();
            self.art = Some(Art {
                design,
                night,
                texture: ctx.load_texture("mascot", img, egui::TextureOptions::NEAREST),
                solid,
            });
        }

        let quiet = now - *self.quiet_since.get_or_insert(now);
        let focused = ctx.input(|i| i.focused);
        // What he looks like now, for how long, and how high he jumps.
        let (mut row, mut frame, mut wait, mut up) = (Row::Idle as usize, 0, f64::INFINITY, 0.0);
        let fast = 1.0 / FAST_FPS;
        if let Some(s) = &self.speech {
            let t = now - s.since;
            let m = match &s.voice {
                Some(v) => v.level().map_or(0, mouth),
                None => 0,
            };
            row = if s.cheer { Row::Cheer } else { Row::Talk } as usize + m;
            frame = (t * FAST_FPS * 0.8) as usize % FRAMES;
            wait = fast * 0.5;
            // The goal: hops while he speaks; a click: one hop.
            let (hops, high) = if s.cheer { (5.0, 4.0) } else { (1.0, 3.0) };
            let h = t / 0.8;
            if h < hops {
                up = ((h.fract() * std::f64::consts::PI).sin() * high).round();
            }
        } else if focused && quiet > FLUTE_AFTER {
            if quiet > FLUTE_AFTER + FLUTE_FOR {
                self.quiet_since = Some(now);
            }
            row = Row::Flute as usize;
            frame = (quiet * FAST_FPS * 0.8) as usize % FRAMES;
            wait = fast;
        } else if focused {
            let (r, f, w) = idle(quiet);
            (row, frame, wait) = (r as usize, f, w.min(FLUTE_AFTER - quiet).max(0.02));
        }
        // The change, and the fireflies: how many of them are up.
        let turned = self.turned.map_or(f64::INFINITY, |t| now - t);
        if turned < TURN {
            if self.speech.is_none() {
                up = ((turned / TURN * std::f64::consts::PI).sin() * 4.0).round();
            }
            wait = wait.min(0.03);
        }
        let flies = if night {
            ((turned - TURN / 2.0) / RISE).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        if night && focused {
            wait = wait.min(1.0 / FLY_FPS);
        }
        wait = wait.min(until_change(clock, dusk, dawn) + 0.05);

        let px = scale(ppp) / ppp;
        let size = vec2(W as f32, H as f32) * px;
        let area = ctx.content_rect();
        let mut pos = place(area, home, size, at);
        if let (Some(grab), Some(p)) = (self.grab, ctx.pointer_latest_pos()) {
            let room = (area.size() - size).max(Vec2::ZERO);
            pos = (p + grab).clamp(area.min, area.min + room);
        }
        // In the reader he slides in from below and out again.
        if hides && let Some(s) = &self.speech {
            let t = ((now - s.since) / SLIDE)
                .min((s.until + LINGER - now) / SLIDE)
                .clamp(0.0, 1.0) as f32;
            let t = t * t * (3.0 - 2.0 * t);
            pos.y += (area.max.y - pos.y) * (1.0 - t);
        }
        let snap = |v: f32| (v * ppp).round() / ppp;
        let pos = pos2(snap(pos.x), snap(pos.y));
        let rect = Rect::from_min_size(pos, size);
        let sprite = rect.translate(vec2(0.0, -(up as f32) * px));

        // Only his own pixels take the pointer.
        let art = self.art.as_ref().expect("loaded above");
        let over = ctx.pointer_latest_pos().is_some_and(|p| {
            let d = (p - sprite.min) / px;
            let (x, y) = (d.x.floor(), d.y.floor());
            x >= 0.0
                && y >= 0.0
                && x < W as f32
                && y < H as f32
                && art.solid[(row * H + y as usize) * W * FRAMES + frame * W + x as usize]
        });
        let texture = art.texture.id();
        let layer = egui::Area::new(egui::Id::unique("mascot"))
            .order(egui::Order::Middle)
            .fixed_pos(pos)
            .constrain(false)
            .fade_in(false)
            .sense(Sense::hover())
            .interactable(!hides && (over || self.grab.is_some()))
            .show(ctx, |ui| {
                let sense = if hides {
                    Sense::hover()
                } else {
                    Sense::click_and_drag()
                };
                let r = ui.allocate_exact_size(size, sense).1;
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !hides, "Mascot"));
                r
            });
        let (r, layer) = (layer.inner, layer.response.layer_id);
        if !hides {
            if r.drag_started()
                && let Some(p) = ctx.input(|i| i.pointer.press_origin())
            {
                self.grab = Some(pos - p);
                self.quiet_since = Some(now);
            }
            if self.grab.is_some() {
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                if !r.dragged() {
                    self.grab = None;
                    shown.moved = Some(shares(area, size, pos));
                    ctx.request_repaint();
                }
            } else if r.hovered() && over {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            if r.clicked() {
                shown.said = Some(self.say_line(design, now));
                ctx.request_repaint();
            }
        }

        let painter = ctx.layer_painter(layer);
        let uv = {
            let (c, l) = (FRAMES as f32, ROWS as f32);
            Rect::from_min_max(
                pos2(frame as f32 / c, row as f32 / l),
                pos2((frame + 1) as f32 / c, (row + 1) as f32 / l),
            )
        };
        if flies > 0.0 {
            let on_dark = reader.map_or_else(palette::dark, |r| r.dark);
            let motion = match row {
                r if r == Row::Flute as usize => Flight::Past,
                r if r >= Row::Cheer as usize => Flight::Out,
                _ => Flight::Around,
            };
            fireflies(&painter, rect.min, px, now, motion, flies, on_dark);
        }
        painter.image(texture, sprite, uv, Color32::WHITE);
        let f = palette::cat();
        let [fill, edge, ink, accent] =
            reader.map_or([f.base, f.surface2, f.text, f.mauve], |r| r.colors);
        if row == Row::Flute as usize && !night {
            match design {
                MascotDesign::Design1 | MascotDesign::Design2 | MascotDesign::Design6 => {
                    notes(&painter, rect.min, px, quiet, accent);
                }
                MascotDesign::Design3
                | MascotDesign::Design4
                | MascotDesign::Design5
                | MascotDesign::Design7
                | MascotDesign::Design8
                | MascotDesign::Design9
                | MascotDesign::Design10
                | MascotDesign::Design11 => {
                    glints(&painter, rect.min, px, quiet);
                }
            }
        }
        if let Some(s) = &self.speech {
            if s.cheer && !night {
                sparks(&painter, rect.min, px, now - s.since);
            }
            bubble(&painter, area, sprite, px, &s.text, [fill, edge, ink]);
        }
        if wait.is_finite() {
            ctx.request_repaint_after(Duration::from_secs_f64(wait.max(0.02)));
        }
        shown
    }
}

/// What he says, beside his head.
fn bubble(
    painter: &egui::Painter,
    area: Rect,
    sprite: Rect,
    px: f32,
    text: &str,
    [fill, edge, ink]: [Color32; 3],
) {
    let galley = painter.layout(
        text.to_owned(),
        FontId::proportional(15.0),
        ink,
        190.0_f32.min(area.width() * 0.5),
    );
    let pad = vec2(11.0, 7.0);
    let size = galley.size() + pad * 2.0;
    // Left of him if it fits, else right; inside the window.
    let y = sprite.top() + 24.0 * px;
    let left = sprite.left() + 10.0 * px;
    let r = if left - size.x >= area.left() + 4.0 {
        Align2::RIGHT_CENTER.anchor_size(pos2(left, y), size)
    } else {
        Align2::LEFT_CENTER.anchor_size(pos2(sprite.right() - 6.0 * px, y), size)
    };
    let room = (area.size() - size).max(Vec2::ZERO);
    let r = Rect::from_min_size(r.min.clamp(area.min, area.min + room), size);
    painter.rect(
        r,
        CornerRadius::same(11),
        fill,
        Stroke::new(1.5, edge),
        egui::StrokeKind::Inside,
    );
    painter.galley(r.min + pad, galley, ink);
}

/// Draw `rows` (x: a pixel) with its corner `(x, y)` sprite pixels from `o`.
fn stamp(
    painter: &egui::Painter,
    o: Pos2,
    px: f32,
    (x, y): (f32, f32),
    rows: &[&str],
    color: Color32,
) {
    for (j, row) in rows.iter().enumerate() {
        for (i, c) in row.bytes().enumerate() {
            if c == b'x' {
                let p = o + vec2(x.round() + i as f32, y.round() + j as f32) * px;
                let r = Rect::from_min_size(p, Vec2::splat(px));
                painter.rect_filled(r, 0.0, color);
            }
        }
    }
}

/// How the fireflies fly.
#[derive(Clone, Copy, PartialEq)]
enum Flight {
    Around,
    /// Out of the bag he holds up.
    Out,
    /// Past him, as he plays.
    Past,
}

/// Where firefly `n` is `t` seconds in (sprite pixels), and how bright (0 to 1).
fn fly(n: usize, t: f64, flight: Flight) -> ([f32; 2], f32) {
    use std::f64::consts::{PI, TAU};
    const HOMES: [[f64; 2]; FLIES] = [
        [-4.0, 28.0],
        [8.0, 8.0],
        [68.0, 48.0],
        [74.0, 66.0],
        [-8.0, 50.0],
        [62.0, 78.0],
        [72.0, 26.0],
        [18.0, -4.0],
        [2.0, 76.0],
        [48.0, -6.0],
        [-6.0, 68.0],
    ];
    let k = n as f64;
    let p = k * 1.618 * TAU;
    let breath = 0.5 + 0.5 * (t * (1.1 + k * 0.13) + p).sin();
    let (x, y, b) = match flight {
        Flight::Around => {
            let [x, y] = HOMES[n];
            let x = x + (t * (0.35 + k * 0.05) + p).sin() * 5.0;
            let y = y + (t * (0.28 + k * 0.04) + p * 1.3).cos() * 6.0;
            (x, y, breath)
        }
        Flight::Out => {
            let q = (t * 0.3 + k / FLIES as f64).fract();
            let x = 9.0 + p.cos() * (6.0 + q * 40.0) + q * 10.0;
            let y = 44.0 - q * 54.0 + (p * 2.0 + t).sin() * 7.0;
            (x, y, (q * PI).sin())
        }
        Flight::Past => {
            let q = (t * 0.13 + k / FLIES as f64).fract();
            let x = -6.0 + q * 82.0 + (p + t * 0.8).sin() * 5.0;
            let y = 40.0 - (q * PI).sin() * 44.0 + (p * 1.7 + t).cos() * 9.0;
            (x, y, (0.35 + 0.65 * breath) * (q * PI).sin())
        }
    };
    ([x as f32, y as f32], b.clamp(0.0, 1.0) as f32)
}
const FLIES: usize = 11;

/// Fireflies behind him: a bright point, a soft cross and a faint halo each.
/// `amount`: how far they are up (0 to 1).
fn fireflies(
    painter: &egui::Painter,
    o: Pos2,
    px: f32,
    t: f64,
    flight: Flight,
    amount: f32,
    on_dark: bool,
) {
    let (core, glow) = if on_dark {
        ([255, 251, 208], [255, 212, 94])
    } else {
        ([184, 106, 0], [242, 169, 14])
    };
    let dot = |x: f32, y: f32, [r, g, b]: [u8; 3], a: f32| {
        let a = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
        if a > 0 {
            let rect = Rect::from_min_size(o + vec2(x, y) * px, Vec2::splat(px));
            painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(r, g, b, a));
        }
    };
    for n in 0..FLIES {
        let ([x, y], b) = fly(n, t, flight);
        let (x, y) = (x.round(), y.round());
        let a = b * amount;
        for j in -3i32..=3 {
            for i in -3i32..=3 {
                let light = match i.abs() + j.abs() {
                    1 => 0.6,
                    2 => 0.24,
                    3 => 0.1,
                    _ => continue,
                };
                dot(x + i as f32, y + j as f32, glow, a * light);
            }
        }
        dot(x, y, core, (0.35 + b).min(1.0) * amount);
    }
}

/// Notes rising from the instrument.
fn notes(painter: &egui::Painter, o: Pos2, px: f32, t: f64, color: Color32) {
    const NOTE: [&str; 5] = ["..xx.", "..x.x", "..x..", "xxx..", "xxx.."];
    for n in 0..3 {
        let q = (t * 0.28 + n as f64 / 3.0).fract() as f32;
        if q < 0.86 {
            let x = 8.0 - q * 5.0 + (q * 9.0 + n as f32).sin() * 2.0;
            stamp(painter, o, px, (x, 36.0 - q * 32.0), &NOTE, color);
        }
    }
}

/// Crisp celadon-and-gold sword glints rising during sword meditation.
fn glints(painter: &egui::Painter, o: Pos2, px: f32, t: f64) {
    const SMALL: [&str; 3] = [".x.", "xxx", ".x."];
    const TINY: [&str; 1] = ["x"];
    let f = palette::cat();
    let colors = [f.teal, f.sapphire, f.yellow];
    for n in 0..4 {
        let q = (t * 0.32 + n as f64 / 4.0).fract() as f32;
        if q < 0.86 {
            let x = 14.0 + (n as f32) * 12.0 + (q * 7.0 + n as f32).sin() * 3.0;
            let y = 55.0 - q * 24.0;
            let rows: &[&str] = if q > 0.18 && q < 0.65 { &SMALL } else { &TINY };
            stamp(painter, o, px, (x, y), rows, colors[n % colors.len()]);
        }
    }
}

/// Sparks around him.
fn sparks(painter: &egui::Painter, o: Pos2, px: f32, t: f64) {
    const SMALL: [&str; 3] = [".x.", "xxx", ".x."];
    const BIG: [&str; 5] = ["..x..", "..x..", "xxxxx", "..x..", "..x.."];
    let f = palette::cat();
    let colors = [f.red, f.yellow, f.mauve, f.teal];
    for n in 0..8 {
        let q = (t * 0.5 + n as f64 * 0.618).fract() as f32;
        if q < 0.85 {
            let a = n as f32 * 2.4;
            let d = 25.0 + q * 5.0;
            let at = (33.0 + a.cos() * d, 36.0 + a.sin() * d);
            let rows: &[&str] = if q > 0.2 && q < 0.6 { &BIG } else { &SMALL };
            stamp(painter, o, px, at, rows, colors[n % colors.len()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheets_have_every_frame() {
        for design in MascotDesign::ALL {
            for night in [false, true] {
                every_frame(design, night);
            }
        }
    }

    fn every_frame(design: MascotDesign, night: bool) {
        let img = sheet(design, night).unwrap();
        assert_eq!(img.size, [W * FRAMES, H * ROWS]);
        for row in 0..ROWS {
            for f in 0..FRAMES {
                let solid =
                    |x: usize, y: usize| img.pixels[(row * H + y) * W * FRAMES + f * W + x].a() > 0;
                let n = (0..H)
                    .flat_map(|y| (0..W).map(move |x| (x, y)))
                    .filter(|&(x, y)| solid(x, y))
                    .count();
                assert!(
                    n > 800,
                    "{design:?} night={night} row {row} frame {f}: {n} pixels"
                );
                let cut = (0..W).any(|x| solid(x, 0) || solid(x, H - 1))
                    || (0..H).any(|y| solid(0, y) || solid(W - 1, y));
                assert!(
                    !cut,
                    "{design:?} night={night} row {row} frame {f} touches its edge"
                );
            }
        }
    }

    #[test]
    fn different_lines_of_at_most_three_seconds() {
        for (voice, day, night) in [
            ("male", LINES, NIGHT_LINES),
            ("female", FEMALE_LINES, FEMALE_NIGHT_LINES),
        ] {
            for (text, clip) in day.iter().chain(night) {
                let (pcm, rate) = crate::reader::decode_clip(clip).unwrap();
                let secs = pcm.len() as f32 / rate as f32;
                assert!((0.3..=3.0).contains(&secs), "{voice} {text}: {secs} s");
                let quick = clip_secs(clip);
                assert!(
                    (quick - f64::from(secs)).abs() < 0.05,
                    "{voice} {text}: {quick}"
                );
                let peak = pcm.iter().fold(0f32, |m, s| m.max(s.abs()));
                assert!((0.2..1.0).contains(&peak), "{voice} {text}: peak {peak}");
            }
        }
        for (text, clip) in WANGLIN_LINES {
            let (pcm, rate) = crate::reader::decode_clip(clip).unwrap();
            let secs = pcm.len() as f32 / rate as f32;
            assert!((0.3..=5.0).contains(&secs), "wanglin {text}: {secs} s");
            let quick = clip_secs(clip);
            assert!(
                (quick - f64::from(secs)).abs() < 0.05,
                "wanglin {text}: {quick}"
            );
            let peak = pcm.iter().fold(0f32, |m, s| m.max(s.abs()));
            assert!((0.2..1.0).contains(&peak), "wanglin {text}: peak {peak}");
        }
        let texts: std::collections::HashSet<_> = LINES
            .iter()
            .chain(NIGHT_LINES)
            .chain(WANGLIN_LINES)
            .map(|l| l.0)
            .collect();
        assert_eq!(
            texts.len(),
            LINES.len() + NIGHT_LINES.len() + WANGLIN_LINES.len(),
            "all different"
        );
        for d in [
            MascotDesign::Design1,
            MascotDesign::Design3,
            MascotDesign::Design4,
            MascotDesign::Design5,
            MascotDesign::Design8,
            MascotDesign::Design9,
            MascotDesign::Design10,
            MascotDesign::Design11,
        ] {
            assert_eq!(line(d, 0), LINES[0], "{d:?}");
            assert_eq!(line(d, LINES.len()), NIGHT_LINES[0], "{d:?}");
        }
        for d in [
            MascotDesign::Design2,
            MascotDesign::Design6,
            MascotDesign::Design7,
        ] {
            assert_eq!(line(d, 0), FEMALE_LINES[0], "{d:?}");
            assert_eq!(line(d, LINES.len()), FEMALE_NIGHT_LINES[0], "{d:?}");
        }
        let wl_start = LINES.len() + NIGHT_LINES.len();
        for d in [
            MascotDesign::Design8,
            MascotDesign::Design9,
            MascotDesign::Design10,
            MascotDesign::Design11,
        ] {
            assert_eq!(line(d, wl_start), WANGLIN_LINES[0], "{d:?}");
            assert_eq!(line(d, wl_start + 4), WANGLIN_LINES[4], "{d:?}");
        }
        // Exclusive lines are not said by other mascots.
        assert_eq!(line(MascotDesign::Design1, wl_start), LINES[0]);
        let mut m = Mascot::default();
        let mut seen_wl = std::collections::HashSet::new();
        for _ in 0..120 {
            let i = m.next_line_for(MascotDesign::Design8);
            if i >= wl_start {
                seen_wl.insert(i - wl_start);
            }
        }
        assert_eq!(seen_wl.len(), WANGLIN_LINES.len());
    }

    #[test]
    fn custom_lines_are_said_by_their_mascots_only() {
        let custom = |text: &str, mascots: Vec<MascotDesign>| MascotLine {
            id: text.into(),
            text: text.into(),
            voice: "speaker:vivian".into(),
            voice_label: "Vivian".into(),
            secs: 1.0,
            mascots,
        };
        let mut m = Mascot::default();
        m.set_custom(vec![
            custom("a", vec![MascotDesign::Design1, MascotDesign::Design2]),
            custom("b", vec![MascotDesign::Design2]),
            custom("c", vec![MascotDesign::Design2]),
        ]);
        // Not given to Design 3: never said by it.
        assert!((0..300).all(|_| matches!(m.next_pick(MascotDesign::Design3), Pick::Own(_))));
        // Design 2: about half the time, each once a round, never twice running.
        let (mut own, mut said, mut last) = (0, [0usize; 3], None);
        for _ in 0..3000 {
            match m.next_pick(MascotDesign::Design2) {
                Pick::Own(_) => own += 1,
                Pick::Custom(i) => {
                    assert_ne!(Some(i), last, "the same twice running");
                    last = Some(i);
                    said[i] += 1;
                }
            }
        }
        assert!((1300..1700).contains(&own), "{own}");
        assert!(said.iter().all(|n| (430..570).contains(n)), "{said:?}");
        // Design 1 has only "a"; a line taken away is no longer said.
        assert!((0..300).all(|_| m.next_pick(MascotDesign::Design1) != Pick::Custom(1)));
        m.set_custom(vec![custom("a", vec![MascotDesign::Design1])]);
        assert!((0..300).all(|_| matches!(m.next_pick(MascotDesign::Design2), Pick::Own(_))));
        m.set_custom(Vec::new());
        assert!((0..300).all(|_| matches!(m.next_pick(MascotDesign::Design1), Pick::Own(_))));
    }

    #[test]
    fn every_line_is_said_before_any_again() {
        let mut m = Mascot::default();
        let mut last = None;
        for _ in 0..50 {
            let mut round: Vec<usize> = Vec::new();
            for _ in 0..LINES.len() {
                let i = m.next_line();
                assert_ne!(Some(i), last, "the same twice running");
                last = Some(i);
                round.push(i);
            }
            round.sort_unstable();
            assert!(round.iter().copied().eq(0..LINES.len()));
        }
    }

    #[test]
    fn the_nights_own_lines_are_said_at_night_and_more_often() {
        let day = LINES.len();
        let mut m = Mascot::default();
        assert!((0..500).all(|_| m.next_line() < day), "not by day");
        m.night = Some(true);
        let mut said = vec![0usize; day + NIGHT_LINES.len()];
        let mut last = None;
        for _ in 0..4200 {
            let i = m.next_line();
            assert_ne!(Some(i), last, "the same twice running");
            last = Some(i);
            said[i] += 1;
        }
        // About 420 times each, and 100 for each of the others.
        assert!(
            said[day..].iter().all(|n| (320..520).contains(n)),
            "{said:?}"
        );
        assert!(
            said[..day].iter().all(|n| (75..125).contains(n)),
            "{said:?}"
        );
        m.night = Some(false);
        assert!((0..500).all(|_| m.next_line() < day), "nor in the morning");
    }

    #[test]
    fn he_stays_where_he_was_put_in_any_window() {
        let size = vec2(140.0, 156.0);
        let window = |w, h| Rect::from_min_size(Pos2::ZERO, vec2(w, h));
        let (area, home) = (window(1200.0, 800.0), window(1200.0, 770.0));
        // His corner, above the status bar.
        assert_eq!(place(area, home, size, None), pos2(1056.0, 612.0));
        // Put back where he was.
        let p = pos2(300.0, 200.0);
        let back = place(area, home, size, Some(shares(area, size, p)));
        assert!((back - p).length() < 0.01, "{back:?}");
        // A corner stays a corner; he never leaves the window.
        let corner = shares(area, size, pos2(1060.0, 0.0));
        let small = window(500.0, 400.0);
        assert_eq!(place(small, small, size, Some(corner)), pos2(360.0, 0.0));
        for at in [[9.0, -3.0], [f32::NAN, 0.5]] {
            let p = place(small, small, size, Some(at));
            assert!(small.contains_rect(Rect::from_min_size(p, size)), "{p:?}");
        }
        // A window smaller than he is.
        let tiny = window(90.0, 60.0);
        assert_eq!(place(tiny, tiny, size, None), Pos2::ZERO);
        assert_eq!(shares(tiny, size, Pos2::ZERO), [1.0, 1.0]);
    }

    const NOON: f64 = 12.0 * 3600.0;
    const DUSK: f64 = 18.0 * 3600.0;
    const DAWN: f64 = 6.0 * 3600.0;

    #[test]
    fn night_is_from_six_to_six() {
        for (h, night) in [(0.0, true), (5.99, true), (6.0, false), (12.0, false)] {
            assert_eq!(is_night(h * 3600.0, DUSK, DAWN), night, "{h}");
            assert_eq!(
                is_night((h + 12.0) * 3600.0, DUSK, DAWN),
                !night,
                "{h} + 12"
            );
        }
        assert_eq!(until_change(17.0 * 3600.0, DUSK, DAWN), 3600.0);
        assert_eq!(until_change(18.0 * 3600.0, DUSK, DAWN), 12.0 * 3600.0);
        assert_eq!(until_change(23.0 * 3600.0, DUSK, DAWN), 7.0 * 3600.0);
        assert_eq!(until_change(5.0 * 3600.0, DUSK, DAWN), 3600.0);
    }

    #[test]
    fn night_starts_and_ends_when_set() {
        let night = |dusk: f64, dawn: f64, hours: [f64; 4]| {
            hours.map(|h| is_night(h * 3600.0, dusk * 3600.0, dawn * 3600.0))
        };
        // Before midnight, at it, after it, and in the morning.
        assert_eq!(
            night(21.5, 6.0, [21.49, 21.5, 5.99, 6.0]),
            [false, true, true, false]
        );
        assert_eq!(
            night(0.0, 6.0, [23.99, 0.0, 5.99, 6.0]),
            [false, true, true, false]
        );
        assert_eq!(
            night(2.0, 6.0, [1.99, 2.0, 5.99, 18.0]),
            [false, true, true, false]
        );
        assert_eq!(
            night(8.0, 6.0, [5.99, 6.0, 7.99, 8.0]),
            [true, false, false, true]
        );
        assert_eq!(night(6.0, 6.0, [5.99, 6.0, 12.0, 23.0]), [true; 4]);
        // Custom night end (e.g. ends at 08:30, or same-evening 18:00..22:00).
        assert_eq!(
            night(20.0, 8.5, [19.99, 20.0, 8.49, 8.5]),
            [false, true, true, false]
        );
        assert_eq!(
            night(18.0, 22.0, [17.99, 18.0, 21.99, 22.0]),
            [false, true, true, false]
        );
        assert_eq!(until_change(1.0 * 3600.0, 2.0 * 3600.0, DAWN), 3600.0);
        assert_eq!(until_change(NOON, 2.0 * 3600.0, DAWN), 14.0 * 3600.0);
        assert_eq!(until_change(7.0 * 3600.0, DUSK, 8.0 * 3600.0), 3600.0);
        assert_eq!(until_change(DUSK, DUSK, DUSK), DAY);
    }

    #[test]
    fn a_time_of_day_is_written_and_read() {
        for m in 0..1440 {
            let text = clock_text(f64::from(m));
            assert_eq!(parse_clock(&text), Some(f64::from(m)), "{text}");
        }
        assert_eq!(clock_text(1085.0), "18:05");
        for (text, m) in [("21", 1260), ("7:5", 425), ("730", 450), ("２1", -1)] {
            let want = (m >= 0).then_some(f64::from(m));
            assert_eq!(parse_clock(text), want, "{text}");
        }
        for bad in ["", "24:00", "12:60", "-1", "noon", "晚上八点", "12345"] {
            assert_eq!(parse_clock(bad), None, "{bad}");
        }
    }

    /// At 18:00 he changes halfway through a hop, not while he speaks, and
    /// back in the morning; opened at night he is as at night at once.
    #[test]
    fn he_changes_at_dusk_and_dawn() {
        let ctx = egui::Context::default();
        palette::install(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));
        let mut t = 0.0;
        let mut step = |m: &mut Mascot, secs: f64, clock: f64| {
            t += secs;
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                focused: true,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                m.show(
                    ui.ctx(),
                    screen,
                    None,
                    None,
                    clock,
                    DUSK,
                    DAWN,
                    MascotDesign::Design1,
                );
            });
            out.textures_delta.clear();
            t
        };
        let (day, night) = (DUSK - 1.0, DUSK);
        let mut m = Mascot::default();
        step(&mut m, 0.1, day);
        assert_eq!((m.night, m.turned), (Some(false), None));
        m.say_line(MascotDesign::Design1, 0.1);
        step(&mut m, 0.1, night);
        assert_eq!(m.night, Some(false), "not while he speaks");
        m.speech = None;
        let began = step(&mut m, 0.1, night);
        assert_eq!(
            (m.night, m.turned),
            (Some(false), Some(began)),
            "hops first"
        );
        step(&mut m, 0.1, night);
        assert_eq!(m.night, Some(false));
        step(&mut m, 0.15, night);
        assert_eq!(m.night, Some(true));
        assert!(m.art.as_ref().is_some_and(|a| a.night));
        step(&mut m, 5.0, night + 5.0);
        assert_eq!(m.turned, Some(began), "once");
        // Back at dawn, with a hop of its own.
        let dawn = step(&mut m, 60.0, DAWN);
        assert_eq!((m.night, m.turned), (Some(true), Some(dawn)));
        step(&mut m, 0.25, DAWN);
        assert_eq!(m.night, Some(false));

        let mut m = Mascot::default();
        step(&mut m, 0.1, night);
        assert_eq!((m.night, m.turned), (Some(true), None));
    }

    #[test]
    fn switching_design_reloads_art() {
        let ctx = egui::Context::default();
        palette::install(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));
        let mut m = Mascot::default();
        let mut t = 0.0;
        for design in MascotDesign::ALL {
            t += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                focused: true,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                m.show(ui.ctx(), screen, None, None, NOON, DUSK, DAWN, design);
            });
            out.textures_delta.clear();
            assert_eq!(m.art.as_ref().map(|a| a.design), Some(design));
        }
    }

    /// Another mascot at startup, then each time the minutes are up, never
    /// while he speaks; with 0 minutes only the first.
    #[test]
    fn shuffle_switches_at_start_then_when_due() {
        let ctx = egui::Context::default();
        let at = |m: &mut Mascot, t: f64, design, every| {
            let mut got = None;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    time: Some(t),
                    ..Default::default()
                },
                |ui| got = m.shuffle(ui.ctx(), design, every),
            );
            out.textures_delta.clear();
            got
        };
        let mut m = Mascot::default();
        let mut d = MascotDesign::Design1;
        for _ in 0..50 {
            let mut fresh = Mascot::default();
            let next = at(&mut fresh, 0.0, d, 0).expect("at startup");
            assert_ne!(next, d);
            assert_eq!(fresh.turned, Some(0.0), "comes in with a hop");
            assert_eq!(at(&mut fresh, 1e6, next, 0), None, "only at startup");
        }
        d = at(&mut m, 1.0, d, 5).unwrap();
        assert_eq!(at(&mut m, 1.0 + 299.0, d, 5), None);
        m.say_line(d, 301.0);
        assert_eq!(at(&mut m, 301.0, d, 5), None, "not while he speaks");
        m.speech = None;
        let next = at(&mut m, 302.0, d, 5).expect("due");
        assert_ne!(next, d);
        assert_eq!(at(&mut m, 302.0 + 299.0, next, 5), None);
        assert!(at(&mut m, 302.0 + 300.0, next, 5).is_some());
        // Every design comes up.
        let mut seen = Vec::new();
        let mut d = MascotDesign::Design1;
        for i in 0..400 {
            d = at(&mut m, 1000.0 + f64::from(i) * 60.0, d, 1).unwrap();
            if !seen.contains(&d) {
                seen.push(d);
            }
        }
        assert_eq!(seen.len(), MascotDesign::ALL.len());
    }

    #[test]
    fn picker_renders_thumbnails_and_switches_design() {
        for d in MascotDesign::ALL {
            let img = preview_image(d).unwrap();
            assert_eq!(img.size, [THUMB_W, THUMB_H]);
            assert!(img.pixels.iter().filter(|p| p.a() > 0).count() > 800);
        }
        let ctx = egui::Context::default();
        palette::install(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(680.0, 200.0));
        let mut m = Mascot::default();
        let mut selected = MascotDesign::Design1;
        let step = |m: &mut Mascot, selected: &mut MascotDesign, events| {
            let mut changed = false;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    changed = m.picker(ui, selected);
                },
            );
            out.textures_delta.clear();
            changed
        };
        assert!(!step(&mut m, &mut selected, vec![]));
        assert!(m.previews.is_some());
        let click = |m: &mut Mascot, selected: &mut MascotDesign, pos| {
            let btn = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            step(m, selected, vec![egui::Event::PointerMoved(pos), btn(true)]);
            step(m, selected, vec![btn(false)])
        };
        // Each tile at ppp=1.0 is 70x79 with 6px spacing (stride 76px).
        assert!(click(&mut m, &mut selected, pos2(115.0, 40.0)));
        assert_eq!(selected, MascotDesign::Design2);
        assert!(click(&mut m, &mut selected, pos2(190.0, 40.0)));
        assert_eq!(selected, MascotDesign::Design3);
        assert!(click(&mut m, &mut selected, pos2(495.0, 40.0)));
        assert_eq!(selected, MascotDesign::Design7);
    }

    #[test]
    fn fireflies_stay_near_him() {
        for flight in [Flight::Around, Flight::Out, Flight::Past] {
            for n in 0..FLIES {
                for k in 0..500 {
                    let ([x, y], b) = fly(n, k as f64 * 0.37, flight);
                    assert!((0.0..=1.0).contains(&b));
                    let near = (-45.0..115.0).contains(&x) && (-25.0..95.0).contains(&y);
                    assert!(near || b < 0.05, "{n}: {x} {y} {b}");
                }
            }
        }
    }

    #[test]
    fn idle_sways_then_rests_and_blinks() {
        assert_eq!(idle(0.0).0, Row::Idle);
        assert_eq!(idle(1.0).1, 5);
        assert_eq!(idle(3.0).1, 0);
        assert_eq!(idle(BLINKS[0] + 0.01).0, Row::Blink);
        assert_eq!(idle(BLINKS[0] + BLINK + 0.01).0, Row::Idle);
        let mut t = 0.0;
        while t < 3.0 * CYCLE {
            let (_, f, wait) = idle(t);
            assert!(f < FRAMES && wait > 0.0 && wait <= CYCLE, "{t}: {f} {wait}");
            t += 0.013;
        }
    }

    /// A real pointer: a click speaks, a drag moves him without speaking, a
    /// see-through pixel lets the click through, and the reader hides him.
    #[test]
    fn clicked_dragged_and_out_of_the_way() {
        let ctx = egui::Context::default();
        palette::install(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));
        let mut m = Mascot::default();
        let mut at = None;
        let mut t = 0.0;
        let mut below = 0;
        let mut step = |m: &mut Mascot, at: &mut Option<[f32; 2]>, events, reader| {
            t += 0.1;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    if ui
                        .interact(screen, egui::Id::unique("below"), Sense::click())
                        .clicked()
                    {
                        below += 1;
                    }
                    let s = m.show(
                        ui.ctx(),
                        screen,
                        *at,
                        reader,
                        NOON,
                        DUSK,
                        DAWN,
                        MascotDesign::Design1,
                    );
                    if s.moved.is_some() {
                        *at = s.moved;
                    }
                },
            );
            out.textures_delta.clear();
            below
        };
        let book = |stays| {
            Some(InReader {
                stays,
                colors: [Color32::BLACK; 4],
                dark: false,
            })
        };
        let hidden = book(false);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mv = egui::Event::PointerMoved;
        let size = vec2(W as f32, H as f32) * scale(1.0);
        let corner = place(screen, screen, size, None);
        // His face, and an empty corner of his frame.
        let face = corner + vec2(31.0, 42.0) * 2.0;
        let empty = corner + vec2(2.0, 2.0) * 2.0;
        for _ in 0..3 {
            step(&mut m, &mut at, vec![mv(face)], None);
        }
        step(&mut m, &mut at, vec![button(face, true)], None);
        let n = step(&mut m, &mut at, vec![button(face, false)], None);
        assert!(m.speech.is_some(), "a click speaks");
        assert_eq!(n, 0, "and doesn't reach what is under him");
        assert_eq!(at, None);
        // Silent again (tests play no sound; the time runs out).
        for _ in 0..60 {
            step(&mut m, &mut at, vec![], None);
        }
        assert!(m.speech.is_none());

        for _ in 0..3 {
            step(&mut m, &mut at, vec![mv(empty)], None);
        }
        step(&mut m, &mut at, vec![button(empty, true)], None);
        let n = step(&mut m, &mut at, vec![button(empty, false)], None);
        assert!(m.speech.is_none());
        assert_eq!(n, 1, "clicked through the gap beside him");

        for _ in 0..3 {
            step(&mut m, &mut at, vec![mv(face)], None);
        }
        step(&mut m, &mut at, vec![button(face, true)], None);
        let to = face - vec2(400.0, 300.0);
        for k in 1..=10 {
            let p = face + (to - face) * (k as f32 / 10.0);
            step(&mut m, &mut at, vec![mv(p)], None);
        }
        step(&mut m, &mut at, vec![button(to, false)], None);
        step(&mut m, &mut at, vec![], None);
        assert!(m.speech.is_none(), "a drag doesn't speak");
        let now = place(screen, screen, size, at);
        let want = corner - vec2(400.0, 300.0);
        assert!((now - want).length() < 1.5, "{now:?}, not {want:?}");

        // In the reader: nothing, until the goal is met.
        let face = now + vec2(31.0, 42.0) * 2.0;
        let n0 = step(&mut m, &mut at, vec![mv(face)], hidden);
        step(&mut m, &mut at, vec![], hidden);
        step(&mut m, &mut at, vec![button(face, true)], hidden);
        let n = step(&mut m, &mut at, vec![button(face, false)], hidden);
        assert_eq!(n, n0 + 1, "the page gets the click");
        let cheer = GoalCheer {
            text: "好".into(),
            secs: 2.0,
            voice: None,
        };
        m.cheer(cheer, 1000.0);
        m.speech.as_mut().unwrap().since = 0.0;
        for _ in 0..3 {
            step(&mut m, &mut at, vec![mv(face)], hidden);
        }
        step(&mut m, &mut at, vec![button(face, true)], hidden);
        let n = step(&mut m, &mut at, vec![button(face, false)], hidden);
        assert_eq!(n, n0 + 2, "also while he cheers");
        assert!(m.speech.as_ref().is_some_and(|s| s.cheer));

        // Told to stay in the reader, he speaks there when clicked, also
        // instead of the cheer, and shields the page.
        let stays = book(true);
        for _ in 0..3 {
            step(&mut m, &mut at, vec![mv(face)], stays);
        }
        step(&mut m, &mut at, vec![button(face, true)], stays);
        let n = step(&mut m, &mut at, vec![button(face, false)], stays);
        assert_eq!(n, n0 + 2, "the page doesn't get it");
        assert!(m.speech.as_ref().is_some_and(|s| !s.cheer));
    }
}
