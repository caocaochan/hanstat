//! The mascot: a small pixel flautist who lives in the lower right corner (or
//! wherever he is dragged), says something encouraging when clicked, and says
//! the cheer when the reader sees today's goal met. In the reader he is out
//! of sight until then, and can't be clicked, unless he is to stay there too.
//!
//! His pictures are `assets/mascot/sheet.png`, a row per expression
//! ([`Row`]) of [`FRAMES`] frames; his lines are Ogg Opus clips read by the
//! designed local voice Citrus (made by the ignored test `mascot_takes`).

use crate::palette;
use crate::reader::{GoalCheer, Voice, clip_secs, say_clip};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2,
    vec2,
};
use std::sync::Arc;
use std::time::Duration;

/// One frame, in sprite pixels.
const W: usize = 70;
const H: usize = 78;
/// Frames in a row: one sway of hair and robes.
const FRAMES: usize = 12;

static SHEET: &[u8] = include_bytes!("../assets/mascot/sheet.png");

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

macro_rules! lines {
    ($($n:literal $text:literal),* $(,)?) => {
        &[$(($text, include_bytes!(concat!("../assets/mascot/line-", $n, ".opus")) as &[u8])),*]
    };
}

/// What he says when clicked, each with its clip (at most 3 s).
pub(crate) static LINES: &[(&str, &[u8])] = lines![
    "01" "加油！",
    "02" "你真棒！",
    "03" "再读一页吧！",
    "04" "坚持就是胜利！",
    "05" "慢慢来，别着急。",
    "06" "今天也要加油哦！",
    "07" "你比昨天更厉害了！",
    "08" "我相信你！",
    "09" "别放弃，你可以的！",
    "10" "你越来越厉害了！",
    "11" "每天进步一点点！",
    "12" "认真读书的你最好看！",
    "13" "累了就休息一下吧。",
    "14" "不认识的字，慢慢学。",
    "15" "哇，太厉害了吧！",
    "16" "有我陪着你呢。",
    "17" "我们一起读书吧！",
    "18" "好样的，继续！",
    "19" "千里之行，始于足下。",
    "20" "熟能生巧，加油哦！",
];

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
    texture: egui::TextureHandle,
    /// Where each frame isn't see-through.
    solid: Vec<bool>,
}

#[derive(Default)]
pub(crate) struct Mascot {
    art: Option<Art>,
    speech: Option<Speech>,
    /// Lines not said yet in this round, the next one last.
    bag: Vec<usize>,
    last: Option<usize>,
    seed: u64,
    /// While dragged: his corner from the pointer.
    grab: Option<Vec2>,
    /// When he was last touched or last played.
    quiet_since: Option<f64>,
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
}

/// The sheet's pixels.
fn sheet() -> Result<egui::ColorImage, String> {
    let img = image::load_from_memory_with_format(SHEET, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?
        .to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

/// Physical pixels per sprite pixel: whole, so that they all look the same.
fn scale(pixels_per_point: f32) -> f32 {
    (2.0 * pixels_per_point).round().max(1.0)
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
    /// The next line: each once, in a new order every round, never the same
    /// twice running.
    fn next_line(&mut self) -> usize {
        if self.seed == 0 {
            use std::hash::{BuildHasher, Hasher};
            let s = std::collections::hash_map::RandomState::new();
            self.seed = s.build_hasher().finish() | 1;
        }
        if self.bag.is_empty() {
            self.bag = (0..LINES.len()).collect();
            for i in (1..self.bag.len()).rev() {
                // xorshift64
                self.seed ^= self.seed << 13;
                self.seed ^= self.seed >> 7;
                self.seed ^= self.seed << 17;
                self.bag.swap(i, (self.seed % (i as u64 + 1)) as usize);
            }
            if self.bag.last() == self.last.as_ref() {
                let n = self.bag.len();
                self.bag.swap(0, n - 1);
            }
        }
        let i = self.bag.pop().unwrap_or(0);
        self.last = Some(i);
        i
    }

    /// Say one of [`LINES`]; what he was saying stops. Its seconds.
    fn say_line(&mut self, now: f64) -> f64 {
        if let Some(v) = self.speech.take().and_then(|s| s.voice) {
            v.stop();
        }
        let i = self.next_line();
        let (text, clip) = LINES[i];
        let secs = clip_secs(clip);
        self.speech = Some(Speech {
            text: text.to_owned(),
            since: now,
            until: now + secs + 0.6,
            voice: Some(say_clip(clip)),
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

    /// Draw him over the window. `home`: where his own corner is (the window
    /// without its status bar); `at`: where he was put; `reader`: over a book.
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        home: Rect,
        at: Option<[f32; 2]>,
        reader: Option<InReader>,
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
        if self.art.is_none() {
            let Ok(img) = sheet() else { return shown };
            let solid = img.pixels.iter().map(|p| p.a() > 0).collect();
            self.art = Some(Art {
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
                shown.said = Some(self.say_line(now));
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
        painter.image(texture, sprite, uv, Color32::WHITE);
        let f = palette::cat();
        let [fill, edge, ink, accent] =
            reader.map_or([f.base, f.surface2, f.text, f.mauve], |r| r.colors);
        if row == Row::Flute as usize {
            notes(&painter, rect.min, px, quiet, accent);
        }
        if let Some(s) = &self.speech {
            if s.cheer {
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

/// Notes rising from the flute.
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
    fn the_sheet_has_every_frame() {
        let img = sheet().unwrap();
        assert_eq!(img.size, [W * FRAMES, H * ROWS]);
        for row in 0..ROWS {
            for f in 0..FRAMES {
                let solid =
                    |x: usize, y: usize| img.pixels[(row * H + y) * W * FRAMES + f * W + x].a() > 0;
                let n = (0..H)
                    .flat_map(|y| (0..W).map(move |x| (x, y)))
                    .filter(|&(x, y)| solid(x, y))
                    .count();
                assert!(n > 800, "row {row} frame {f}: {n} pixels");
                let cut = (0..W).any(|x| solid(x, 0) || solid(x, H - 1))
                    || (0..H).any(|y| solid(0, y) || solid(W - 1, y));
                assert!(!cut, "row {row} frame {f} touches its edge");
            }
        }
    }

    #[test]
    fn twenty_lines_of_at_most_three_seconds() {
        assert_eq!(LINES.len(), 20);
        for (text, clip) in LINES {
            let (pcm, rate) = crate::reader::decode_clip(clip).unwrap();
            let secs = pcm.len() as f32 / rate as f32;
            assert!((0.3..=3.0).contains(&secs), "{text}: {secs} s");
            let quick = clip_secs(clip);
            assert!((quick - f64::from(secs)).abs() < 0.05, "{text}: {quick}");
            let peak = pcm.iter().fold(0f32, |m, s| m.max(s.abs()));
            assert!((0.2..1.0).contains(&peak), "{text}: peak {peak}");
        }
        let texts: std::collections::HashSet<_> = LINES.iter().map(|l| l.0).collect();
        assert_eq!(texts.len(), 20, "all different");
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
                    let s = m.show(ui.ctx(), screen, *at, reader);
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
