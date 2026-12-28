//! The scenes. Everything that moves is a pure function of the size and the seconds,
//! independent of the frame rate, in logical pixels.
use super::Season;
use super::drawing::{Drawing, Paint};
use std::f32::consts::{PI, TAU};

/// A card on Home, relative to the painted area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Stage {
    pub width: f32,
    pub height: f32,
    pub dark: bool,
    /// False with reduced motion: only what stands still is drawn.
    pub animate: bool,
    /// Free width beside the content.
    pub margin: f32,
    /// Nothing is written in the top left corner, so a small ornament fits there.
    pub free_corner: bool,
    /// Height of a see-through bar with text at the top, where nothing may hang through.
    pub bar: f32,
    /// Where the first card begins before any scrolling.
    pub header: f32,
    /// Continue reading, Today, Activity, Totals: those now laid out.
    pub cards: [Option<Card>; 4],
    pub seconds: f32,
}

/// Room for the large ornaments.
enum Room {
    /// In the margins, at this scale.
    Sides(f32),
    /// Half size in the top left corner.
    Corner,
    Nowhere,
}

impl Stage {
    fn room(&self) -> Room {
        if self.margin >= 56.0 {
            Room::Sides((self.margin / 160.0).clamp(0.35, 1.35))
        } else if self.free_corner {
            Room::Corner
        } else {
            Room::Nowhere
        }
    }

    /// The clock, standing still with reduced motion.
    fn time(&self) -> f32 {
        if self.animate { self.seconds } else { 0.0 }
    }

    /// One thing for so many square pixels.
    fn count(&self, each: f32, least: usize, most: usize) -> usize {
        ((self.width * self.height / each) as usize).clamp(least, most)
    }
}

/// A small repeatable generator, so a scene is the same in every frame.
struct Random(u32);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 / 16777216.0
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[((self.next() * from.len() as f32) as usize).min(from.len() - 1)]
    }
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let x = ((x - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Something in the air.
struct Mote {
    at: [f32; 2],
    /// 0 far away, 1 near.
    depth: f32,
    phase: f32,
    /// Its own number from 0 to 1.
    own: f32,
    sway: f32,
    index: usize,
}

struct Drift {
    seed: u32,
    count: usize,
    /// Pixels a second, far and near; negative rises.
    speed: [f32; 2],
    wind: f32,
    sway: f32,
    pad: f32,
}

impl Drift {
    fn each(&self, stage: &Stage, mut draw: impl FnMut(Mote)) {
        let mut random = Random(self.seed);
        let t = stage.seconds;
        for index in 0..self.count {
            let depth = random.next();
            let phase = random.next() * TAU;
            let (x, y) = (random.next(), random.next());
            let pace = random.next();
            let own = random.next();
            let sway = (t * (0.45 + pace * 0.5) + phase).sin();
            let x = stage.width * x
                + self.wind * t * (0.6 + depth * 0.6)
                + self.sway * (0.5 + depth) * sway;
            let y = stage.height * y + t * mix(self.speed[0], self.speed[1], depth);
            draw(Mote {
                at: [
                    x.rem_euclid(stage.width + 2.0 * self.pad) - self.pad,
                    y.rem_euclid(stage.height + 2.0 * self.pad) - self.pad,
                ],
                depth,
                phase,
                own,
                sway,
                index,
            });
        }
    }
}

/// Places along a card's top edge, thicker around two heaps: x and the density there.
fn scatter(seed: u32, width: f32, step: f32, mut put: impl FnMut(f32, f32, &mut Random)) {
    let mut random = Random(seed.wrapping_mul(7919).wrapping_add(13));
    random.next();
    let first = 0.12 + random.next() * 0.2;
    let second = 0.62 + random.next() * 0.26;
    let mut x = 12.0;
    while x < width - 12.0 {
        let u = x / width;
        let density =
            (-((u - first) / 0.13).powi(2)).exp() + (-((u - second) / 0.15).powi(2)).exp();
        if random.next() < 0.16 + 0.84 * density {
            put(x, density, &mut random);
        }
        x += step * (0.5 + random.next());
    }
}

// ---- Things

/// How wide something flat looks while it turns over.
fn turned(tilt: f32, least: f32) -> f32 {
    least + (1.0 - least) * tilt.cos().abs()
}

fn side<T>(tilt: f32, [front, back]: [T; 2]) -> T {
    if tilt.cos() > 0.0 { front } else { back }
}

fn petal_outline(d: &mut Drawing) {
    d.move_to(0.0, 1.0);
    d.cubic_to([-0.95, 0.45], [-0.85, -0.7], [-0.2, -1.0]);
    d.line_to(0.0, -0.7);
    d.line_to(0.2, -1.0);
    d.cubic_to([0.85, -0.7], [0.95, 0.45], [0.0, 1.0]);
}

fn petal(d: &mut Drawing, at: [f32; 2], r: f32, turn: f32, tilt: f32, pink: &Pink, alpha: f32) {
    d.at(at, turn, [r * 0.82, r * turned(tilt, 0.18)], |d| {
        petal_outline(d);
        d.fill((side(tilt, [pink.front, pink.back]), alpha));
    });
}

/// (front, back) of maple leaves.
const MAPLE: [[u32; 2]; 4] = [
    [0xe2683a, 0xb8432c],
    [0xd6453a, 0xa02f35],
    [0xf3a13a, 0xcf7528],
    [0xc9532f, 0x94362e],
];
/// Where a maple leaf's stem ends, for a leaf of size 1.
const MAPLE_STEM: f32 = 0.95;
const GINKGO: [[u32; 2]; 2] = [[0xf8c545, 0xdc9c2b], [0xffd766, 0xe6ad35]];

fn maple(
    d: &mut Drawing,
    at: [f32; 2],
    r: f32,
    turn: f32,
    tilt: f32,
    colours: [u32; 2],
    alpha: f32,
) {
    const HALF: [[f32; 2]; 13] = [
        [0.0, -1.0],
        [0.17, -0.64],
        [0.34, -0.72],
        [0.3, -0.34],
        [0.52, -0.52],
        [0.6, -0.38],
        [0.92, -0.42],
        [0.8, -0.16],
        [0.9, -0.04],
        [0.46, 0.28],
        [0.52, 0.44],
        [0.07, 0.36],
        [0.05, MAPLE_STEM],
    ];
    d.at(at, turn, [r * turned(tilt, 0.22), r], |d| {
        for [x, y] in HALF {
            d.line_to(x, y);
        }
        for [x, y] in HALF[1..].iter().rev() {
            d.line_to(-x, *y);
        }
        d.fill((side(tilt, colours), alpha));
        if r > 9.0 {
            for [[x0, y0], [x1, y1]] in [
                [[0.0, 0.9], [0.0, -0.8]],
                [[0.0, 0.3], [0.72, -0.2]],
                [[0.0, 0.3], [-0.72, -0.2]],
                [[0.0, 0.05], [0.34, -0.5]],
                [[0.0, 0.05], [-0.34, -0.5]],
            ] {
                d.move_to(x0, y0);
                d.line_to(x1, y1);
            }
            d.stroke(0.06, (0xffffff, 0.2 * alpha));
        }
    });
}

fn ginkgo(
    d: &mut Drawing,
    at: [f32; 2],
    r: f32,
    turn: f32,
    tilt: f32,
    colours: [u32; 2],
    alpha: f32,
) {
    d.at(at, turn, [r * turned(tilt, 0.22), r], |d| {
        d.move_to(-0.05, 1.0);
        d.line_to(-0.05, 0.38);
        d.cubic_to([-0.3, 0.1], [-0.8, 0.06], [-1.0, -0.2]);
        d.quad_to(-0.86, -0.74, -0.46, -0.85);
        d.quad_to(-0.15, -0.93, -0.06, -0.42);
        d.line_to(0.06, -0.42);
        d.quad_to(0.15, -0.93, 0.46, -0.85);
        d.quad_to(0.86, -0.74, 1.0, -0.2);
        d.cubic_to([0.8, 0.06], [0.3, 0.1], [0.05, 0.38]);
        d.line_to(0.05, 1.0);
        d.fill((side(tilt, colours), alpha));
        if r > 9.0 {
            for [x, y] in [[-0.8, -0.3], [-0.45, -0.62], [0.8, -0.3], [0.45, -0.62]] {
                d.move_to(0.0, 0.4);
                d.line_to(x, y);
            }
            d.stroke(0.05, (0xffffff, 0.33 * alpha));
        }
    });
}

struct Pink {
    front: u32,
    back: u32,
    pale: u32,
    heart: u32,
}

fn pink(dark: bool) -> Pink {
    if dark {
        Pink {
            front: 0xffc4d8,
            back: 0xf394b6,
            pale: 0xffdbe7,
            heart: 0xd9578a,
        }
    } else {
        Pink {
            front: 0xf79dbd,
            back: 0xe0709b,
            pale: 0xffc0d4,
            heart: 0xc8457a,
        }
    }
}

fn blossom(d: &mut Drawing, at: [f32; 2], r: f32, turn: f32, pink: &Pink) {
    d.at(at, turn, [r, r], |d| {
        for (petals, colour) in [([1, 3].as_slice(), pink.front), (&[0, 2, 4], pink.pale)] {
            for &k in petals {
                let (sin, cos) = (k as f32 * TAU / 5.0).sin_cos();
                let centre = [0.56 * sin, -0.56 * cos];
                d.at(
                    centre,
                    k as f32 * TAU / 5.0 + PI,
                    [0.6, 0.54],
                    petal_outline,
                );
            }
            d.fill(colour);
        }
        d.ellipse([0.0; 2], [0.2; 2]);
        d.fill(pink.heart);
        for k in 0..5 {
            let (sin, cos) = (k as f32 * TAU / 5.0 + 0.3).sin_cos();
            d.ellipse([sin * 0.34, -cos * 0.34], [0.07; 2]);
        }
        d.fill(0xffe08a);
    });
}

fn osmanthus(d: &mut Drawing, at: [f32; 2], r: f32, turn: f32, dark: bool, alpha: f32) {
    let (petals, heart) = if dark {
        (0xffcf55, 0xf08f2a)
    } else {
        (0xefa722, 0xc86a12)
    };
    d.at(at, turn, [r, r], |d| {
        for (centre, radii) in [
            ([0.55, 0.0], [0.5, 0.4]),
            ([-0.55, 0.0], [0.5, 0.4]),
            ([0.0, 0.55], [0.4, 0.5]),
            ([0.0, -0.55], [0.4, 0.5]),
        ] {
            d.ellipse(centre, radii);
        }
        d.fill((petals, alpha));
        d.ellipse([0.0; 2], [0.24; 2]);
        d.fill((heart, alpha));
    });
}

fn paper(d: &mut Drawing, at: [f32; 2], turn: f32, [w, h]: [f32; 2], colour: (u32, f32)) {
    d.at(at, turn, [1.0, 1.0], |d| {
        d.bar([-w / 2.0, -h / 2.0], [w, h], 0.7);
        d.fill(colour);
    });
}

fn glint(d: &mut Drawing, [x, y]: [f32; 2], r: f32, colour: (u32, f32)) {
    d.move_to(x, y - r);
    d.quad_to(x, y, x + r * 0.7, y);
    d.quad_to(x, y, x, y + r);
    d.quad_to(x, y, x - r * 0.7, y);
    d.quad_to(x, y, x, y - r);
    d.fill(colour);
}

/// A red lantern on a cord from the top edge.
fn lantern(d: &mut Drawing, at: [f32; 2], cord: f32, r: f32, t: f32, phase: f32, dark: bool) {
    d.at(at, (t * 0.8 + phase).sin() * 0.045, [1.0, 1.0], |d| {
        d.move_to(0.0, 0.0);
        d.line_to(0.0, cord);
        d.stroke(1.4, if dark { 0xe0b45a } else { 0xb9852c });
        let y = cord + r * 0.86;
        let (light, strength) = if dark {
            (0xff6040, 0.42)
        } else {
            (0xf05a46, 0.24)
        };
        d.glow(
            [0.0, y],
            r * 2.7,
            light,
            strength + 0.03 * (t * 2.1 + phase).sin(),
        );
        for (width, colour) in [
            (1.0, (0xbb2136, 1.0)),
            (0.82, (0xd6323a, 1.0)),
            (0.58, (0xec483d, 1.0)),
            (0.36, (0xff9a5c, 0.55)),
        ] {
            d.ellipse([0.0, y], [r * width, r * 0.8]);
            d.fill(colour);
        }
        for k in [0.35, 0.72] {
            d.move_to(r * k, y);
            d.arc([0.0, y], [r * k, r * 0.8], 0.0, TAU);
        }
        d.move_to(0.0, y - r * 0.8);
        d.line_to(0.0, y + r * 0.8);
        d.stroke(1.1, (0xffcf6a, 0.53));
        let swing = (t * 0.8 + phase - 0.7).sin() * r * 0.12;
        for i in -3..=3 {
            let i = i as f32 * r;
            d.move_to(i * 0.055, y + r * 1.12);
            d.quad_to(i * 0.08, y + r * 1.5, i * 0.085 + swing, y + r * 1.95);
        }
        d.stroke(1.2, 0xe5404a);
        for edge in [-0.8, 0.8] {
            d.bar(
                [-r * 0.42, y + r * edge - r * 0.1],
                [r * 0.84, r * 0.2],
                r * 0.06,
            );
        }
        d.ellipse([0.0, y + r * 1.04], [r * 0.13; 2]);
        d.fill(0xf0bd55);
    });
}

fn sky_lantern(d: &mut Drawing, [x, y]: [f32; 2], r: f32, alpha: f32, t: f32, phase: f32) {
    d.glow([x, y + r * 0.2], r * 3.0, 0xff9e42, alpha * 0.42);
    d.at([x, y], (t * 0.6 + phase).sin() * 0.07, [r, r], |d| {
        d.move_to(-0.62, 1.0);
        d.quad_to(-1.0, -0.1, -0.72, -0.85);
        d.quad_to(0.0, -1.45, 0.72, -0.85);
        d.quad_to(1.0, -0.1, 0.62, 1.0);
        d.fill(Paint {
            top: (0xe86234, alpha),
            bottom: (0xffd488, alpha),
        });
        d.ellipse([0.0, 0.86], [0.26, 0.3 + 0.05 * (t * 9.0 + phase).sin()]);
        d.fill((0xfffad7, alpha));
    });
}

/// `flap` runs from -1 (wings down) to 1.
fn bat(d: &mut Drawing, at: [f32; 2], r: f32, flap: f32, turn: f32, colour: u32, eyes: bool) {
    d.at(at, turn, [r, r], |d| {
        for s in [-1.0, 1.0] {
            d.move_to(0.0, -0.14);
            d.quad_to(s * 0.4, -0.45 * flap - 0.24, s, -0.5 * flap);
            d.quad_to(s * 0.88, 0.02 - 0.22 * flap, s * 0.74, 0.2 - 0.2 * flap);
            d.quad_to(s * 0.6, 0.02 - 0.1 * flap, s * 0.42, 0.24 - 0.06 * flap);
            d.quad_to(s * 0.24, 0.08, 0.0, 0.34);
            d.polygon(&[[s * 0.14, -0.22], [s * 0.12, -0.46], [s * 0.01, -0.3]]);
        }
        d.ellipse([0.0, 0.04], [0.13, 0.26]);
        d.ellipse([0.0, -0.2], [0.14; 2]);
        d.fill(colour);
        if eyes {
            for s in [-0.055, 0.055] {
                d.ellipse([s, -0.2], [0.03; 2]);
            }
            d.fill(0xffd866);
        }
    });
}

fn pumpkin(d: &mut Drawing, at: [f32; 2], r: f32, t: f32, phase: f32, grin: bool) {
    let candle = 0.82 + 0.1 * (t * 7.0 + phase).sin() + 0.08 * (t * 11.3 + phase * 2.0).sin();
    d.at(at, 0.0, [r, r], |d| {
        d.glow([0.0, -0.6], 2.3, 0xff8c28, 0.34 * candle);
        for (x, width, colour) in [
            (-0.62, 0.42, 0xcf5a1c),
            (0.62, 0.42, 0xc4501a),
            (-0.33, 0.46, 0xea7424),
            (0.34, 0.46, 0xe06a20),
            (0.0, 0.44, 0xfb8d33),
        ] {
            d.ellipse([x, -0.66], [width, 0.68]);
            d.fill(colour);
        }
        d.move_to(-0.13, -1.24);
        d.quad_to(-0.1, -1.55, 0.16, -1.72);
        d.line_to(0.3, -1.6);
        d.quad_to(0.12, -1.45, 0.15, -1.24);
        d.fill(0x5f7a3a);
        let light = (
            0xff0078 | (((214.0 + 30.0 * candle) as u32).min(255) << 8),
            0.75 + 0.25 * candle,
        );
        if grin {
            for s in [-1.0, 1.0] {
                d.polygon(&[[s * 0.2, -0.7], [s * 0.56, -0.7], [s * 0.38, -1.02]]);
            }
            d.move_to(-0.62, -0.5);
            d.quad_to(0.0, -0.34, 0.62, -0.5);
            d.quad_to(0.4, -0.1, 0.0, -0.1);
            d.quad_to(-0.4, -0.1, -0.62, -0.5);
            d.fill(light);
            for ([x, y], h) in [([-0.26, -0.46], 0.16), ([0.14, -0.27], 0.16)] {
                d.polygon(&[[x, y], [x + 0.17, y], [x + 0.17, y + h], [x, y + h]]);
            }
            d.fill(0xd9621d);
        } else {
            for s in [-0.34, 0.34] {
                d.ellipse([s, -0.8], [0.13; 2]);
            }
            d.ellipse([0.0, -0.42], [0.16, 0.2]);
            d.fill(light);
        }
    });
}

fn ghost(d: &mut Drawing, at: [f32; 2], r: f32, t: f32, dark: bool) {
    let look = (t * 0.9).sin() * 0.09;
    d.at(at, (t * 1.7).sin() * 0.05, [r, r], |d| {
        let (light, strength) = if dark {
            (0xd6cdff, 0.26)
        } else {
            (0x8468ce, 0.34)
        };
        d.glow([0.0, -0.7], 1.9, light, strength);
        let body = |d: &mut Drawing| {
            d.move_to(-0.72, 0.9);
            d.line_to(-0.72, -0.6);
            d.cubic_to([-0.72, -1.6], [0.72, -1.6], [0.72, -0.6]);
            d.line_to(0.72, 0.9);
        };
        body(d);
        d.fill(if dark { 0xf3efff } else { 0xffffff });
        if !dark {
            body(d);
            d.stroke(0.07, 0x9d8bd0);
        }
        let blink = if t.rem_euclid(3.4) < 0.12 { 0.1 } else { 1.0 };
        for s in [-0.25, 0.25] {
            d.ellipse([s + look, -0.66], [0.1, 0.16 * blink]);
        }
        d.ellipse([look, -0.36], [0.08, 0.1]);
        d.fill(0x3a2f5e);
        for s in [-0.46, 0.46] {
            d.ellipse([s + look, -0.45], [0.11, 0.07]);
        }
        d.fill((0xffb3c9, 0.67));
    });
}

/// Lanterns on a pole that comes in from the left edge: x, cord, size and phase of each.
fn pole(d: &mut Drawing, y: f32, k: f32, lanterns: &[[f32; 4]], t: f32, dark: bool) {
    let reach = lanterns.iter().map(|l| l[0]).fold(0.0, f32::max) + 9.0 * k;
    let at = |x: f32| y - x * 0.07;
    d.move_to(-6.0, at(-6.0));
    d.line_to(reach, at(reach));
    d.stroke(3.4 * k, if dark { 0x7a5a50 } else { 0x8a6552 });
    for &[x, cord, r, phase] in lanterns {
        lantern(d, [x, at(x)], cord, r, t, phase, dark);
    }
}

/// Lengths of a cobweb's spokes, from the right edge round to straight down.
const SPOKES: [f32; 6] = [1.0, 0.86, 1.05, 0.92, 1.04, 0.96];

/// The place on a spoke at a share of its length.
fn on_web(radius: f32, spoke: usize, share: f32) -> [f32; 2] {
    let (sin, cos) = (spoke as f32 / 5.0 * PI / 2.0).sin_cos();
    let r = radius * SPOKES[spoke] * share;
    [cos * r, sin * r]
}

/// A quarter of a cobweb around the origin. The outer ring ties the spokes together,
/// so that no strand ends in the air.
fn web(d: &mut Drawing, radius: f32, from: f32, colour: (u32, f32)) {
    for spoke in 0..SPOKES.len() {
        let [x0, y0] = on_web(radius, spoke, from / radius);
        let [x1, y1] = on_web(radius, spoke, 1.0);
        d.move_to(x0, y0);
        d.line_to(x1, y1);
    }
    for ring in [0.2, 0.37, 0.56, 0.77, 1.0] {
        for spoke in 0..5 {
            let ([x0, y0], [x1, y1]) =
                (on_web(radius, spoke, ring), on_web(radius, spoke + 1, ring));
            let (sin, cos) = ((spoke as f32 + 0.5) / 5.0 * PI / 2.0).sin_cos();
            let sag = radius * ring * 0.83;
            d.move_to(x0, y0);
            d.quad_to(cos * sag, sin * sag, x1, y1);
        }
    }
    d.stroke(1.0, colour);
}

/// A dandelion seed under its parachute.
fn seed_outline(d: &mut Drawing, hairs: i32) {
    d.move_to(0.0, 1.1);
    d.line_to(0.0, 0.0);
    for k in -hairs..=hairs {
        let (sin, cos) = (k as f32 * 1.2 / hairs as f32).sin_cos();
        d.move_to(0.0, 0.0);
        d.line_to(sin * 0.44, -cos * 0.38);
        d.line_to(sin * 0.95, -cos * 0.85);
    }
}

fn seed(d: &mut Drawing, at: [f32; 2], r: f32, turn: f32, alpha: f32) {
    d.at(at, turn, [r, r], |d| {
        seed_outline(d, 4);
        d.stroke(0.07, (SEED, alpha));
        d.ellipse([0.0, 1.05], [0.09, 0.2]);
        d.fill((SEED, alpha));
    });
}

const SEED: u32 = 0x7b71a4;

fn dandelion(d: &mut Drawing, [x, y]: [f32; 2], height: f32, t: f32) {
    let bend = (t * 0.7 + x).sin() * 5.0;
    d.move_to(x, y);
    d.quad_to(x, y - height * 0.6, x + bend, y - height);
    d.stroke(2.0, 0x7fa985);
    d.at([x + bend, y - height], 0.0, [1.0, 1.0], |d| {
        for k in 0..13 {
            let turn = k as f32 * TAU / 13.0;
            let (sin, cos) = turn.sin_cos();
            d.at([sin * 9.0, -cos * 9.0], turn, [7.0, 7.0], |d| {
                seed_outline(d, 3)
            });
        }
        d.stroke(0.5, 0x8279a8);
        d.ellipse([0.0; 2], [3.0; 2]);
        d.fill(0x7fa985);
    });
}

/// Blades along the bottom edge in three rows.
fn grass(d: &mut Drawing, stage: &Stage, tall: f32) {
    let colours = if stage.dark {
        [0x17303a, 0x1c3d44, 0x234c4e]
    } else {
        [0xc3d9c6, 0xaed0b2, 0x98c3a0]
    };
    let mut random = Random(9);
    let (h, t) = (stage.height, stage.time());
    for (row, colour) in colours.into_iter().enumerate() {
        let row = row as f32;
        for i in 0..(stage.width / 9.0).ceil() as usize {
            let x = (i as f32 + random.next()) * 9.0;
            let rise = tall
                * (0.45 + 0.55 * random.next())
                * (1.0 - row * 0.22)
                * (0.75 + 0.35 * (x * 0.011 + row * 2.0).sin());
            let bend = (random.next() - 0.5) * 26.0 + (t * 0.9 + x * 0.012 + row).sin() * 5.0;
            let half = 1.6 + random.next() * 1.5;
            const STEPS: usize = 4;
            // Up one side and down the other.
            let up = (0..=STEPS).map(|step| (step, -half));
            for (step, half) in up.chain((0..=STEPS).rev().map(|step| (step, half))) {
                let u = step as f32 / STEPS as f32;
                let along = x + bend * (0.4 * u + 0.6 * u * u);
                d.line_to(along + half * (1.0 - u), h - rise * u);
            }
            d.end_contour();
        }
        d.fill_ribbons(colour);
    }
}

/// Branch lines from the corner inwards.
const TWIGS: [&[[f32; 2]]; 5] = [
    &[
        [-12.0, 34.0],
        [40.0, 58.0],
        [80.0, 98.0],
        [106.0, 150.0],
        [112.0, 214.0],
    ],
    &[[40.0, 58.0], [84.0, 50.0], [122.0, 64.0], [146.0, 92.0]],
    &[[80.0, 98.0], [58.0, 142.0], [52.0, 192.0], [60.0, 246.0]],
    &[[106.0, 150.0], [132.0, 172.0], [142.0, 206.0]],
    &[[11.5, 43.5], [20.0, 84.0], [10.0, 124.0]],
];
/// Where something grows: the twig, its piece and how far along that.
const NODES: [(usize, usize, f32); 20] = [
    (0, 0, 1.0),
    (1, 0, 1.0),
    (1, 1, 0.5),
    (1, 1, 1.0),
    (1, 2, 1.0),
    (0, 1, 1.0),
    (0, 2, 0.5),
    (0, 2, 1.0),
    (3, 0, 0.6),
    (3, 0, 1.0),
    (3, 1, 1.0),
    (0, 3, 0.5),
    (0, 3, 1.0),
    (2, 0, 0.6),
    (2, 1, 0.35),
    (2, 1, 1.0),
    (2, 2, 0.5),
    (2, 2, 1.0),
    (4, 0, 1.0),
    (4, 1, 0.6),
];

/// Start, two control points and end of a piece of a twig, which passes its joints smoothly.
fn piece(twig: usize, piece: usize) -> [[f32; 2]; 4] {
    let points = TWIGS[twig];
    let (from, to) = (points[piece], points[piece + 1]);
    let before = points[piece.saturating_sub(1)];
    let after = points[(piece + 2).min(points.len() - 1)];
    [
        from,
        std::array::from_fn(|i| from[i] + (to[i] - before[i]) / 6.0),
        std::array::from_fn(|i| to[i] - (after[i] - from[i]) / 6.0),
        to,
    ]
}

/// The node's place in the middle of the drawn wood.
fn node((twig, part, t): (usize, usize, f32)) -> [f32; 2] {
    let [from, a, b, to] = piece(twig, part);
    let u = 1.0 - t;
    std::array::from_fn(|i| {
        u * u * u * from[i] + 3.0 * u * u * t * a[i] + 3.0 * u * t * t * b[i] + t * t * t * to[i]
    })
}

/// `grow` gets the place, a number from 0 to 1 and the index.
fn branch(
    d: &mut Drawing,
    stage: &Stage,
    left: bool,
    wood: u32,
    mut grow: impl FnMut(&mut Drawing, [f32; 2], f32, usize),
) {
    let (x, scale) = match stage.room() {
        Room::Sides(k) if left => (0.0, [k, k]),
        Room::Sides(k) => (stage.width, [-k, k]),
        Room::Corner => (0.0, [0.5, 0.5]),
        Room::Nowhere => return,
    };
    let turn = (stage.time() * 0.55).sin() * 0.012;
    d.at([x, stage.bar], turn, scale, |d| {
        for (i, twig) in TWIGS.iter().enumerate() {
            let (thick, thin) = if i == 0 { (7.5, 2.4) } else { (4.0, 1.4) };
            for n in 0..twig.len() - 1 {
                let [[x, y], a, b, to] = piece(i, n);
                d.move_to(x, y);
                d.cubic_to(a, b, to);
                let width = mix(thick, thin, (n + 1) as f32 / twig.len() as f32);
                d.stroke(width, wood);
            }
        }
        let mut random = Random(77);
        for (i, at) in NODES.into_iter().enumerate() {
            grow(d, node(at), random.next(), i);
        }
    });
}

fn moon(d: &mut Drawing, stage: &Stage, day: u8) {
    let ([cx, cy], r, small) = match stage.room() {
        Room::Sides(k) => (
            [
                stage.width - stage.margin + 44.0 * k,
                stage.header + 34.0 * k,
            ],
            78.0 * k,
            false,
        ),
        Room::Corner => ([92.0, stage.header + 16.0], 54.0, true),
        Room::Nowhere => ([stage.width * 0.52, stage.header + 16.0], 54.0, true),
    };
    let dark = stage.dark;
    let full = day >= 7;
    let lit = 0.5 + f32::from(day.min(7)) / 14.0;
    let (light, strength) = if dark {
        (0xffe296, 0.3)
    } else {
        (0xffce6e, 0.42)
    };
    d.glow(
        [cx, cy],
        r * if full { 3.6 } else { 2.7 },
        light,
        strength * (0.55 + lit * 0.5),
    );
    d.at([cx, cy], 0.0, [r, r], |d| {
        d.ellipse([0.0; 2], [1.0; 2]);
        d.fill(if dark { 0x2a3355 } else { 0xdcd6ea });
        // The bright side: the right half and as much of the left as the day shows.
        let bulge = 2.0 * lit - 1.0;
        d.arc([0.0; 2], [1.0; 2], -PI / 2.0, PI / 2.0);
        d.arc([0.0; 2], [bulge, 1.0], PI / 2.0, PI * 1.5);
        d.fill(Paint {
            top: (0xfff8df, 1.0),
            bottom: (0xffe29c, 1.0),
        });
        if full {
            // The jade rabbit with its mortar.
            let (at, scale) = if small {
                ([0.05, -0.68], 0.55 / 78.0)
            } else {
                ([12.0 / 78.0, -4.0 / 78.0], 1.0 / 78.0)
            };
            d.at(at, 0.0, [scale, scale], |d| {
                d.ellipse([-16.0, 24.0], [20.0, 16.0]);
                d.ellipse([2.0, 4.0], [12.0, 10.5]);
                for (x, turn) in [(-3.0, -0.42), (4.0, 0.05)] {
                    d.at([x, -3.0], turn, [1.0, 1.0], |d| {
                        d.ellipse([0.0, -15.0], [4.2, 14.0])
                    });
                }
                d.ellipse([-35.0, 28.0], [5.5; 2]);
                d.at([8.0, 20.0], 0.5, [1.0, 1.0], |d| {
                    d.ellipse([0.0; 2], [10.0, 4.0])
                });
                d.move_to(16.0, 28.0);
                d.line_to(38.0, 28.0);
                d.quad_to(38.0, 42.0, 31.0, 42.0);
                d.line_to(23.0, 42.0);
                d.quad_to(16.0, 42.0, 16.0, 28.0);
                d.at([20.0, 20.0], 0.5, [1.0, 1.0], |d| {
                    d.polygon(&[[-2.0, -20.0], [2.4, -20.0], [2.4, 6.0], [-2.0, 6.0]])
                });
                d.ellipse([-8.0, 39.0], [22.0, 3.4]);
                d.fill((0xdfae5c, 0.6));
            });
        } else {
            for [x, y, a, b, turn] in [
                [22.0, -26.0, 20.0, 14.0, 0.3],
                [34.0, 4.0, 14.0, 18.0, -0.2],
                [8.0, 24.0, 18.0, 10.0, 0.1],
                [-22.0, -10.0, 16.0, 20.0, 0.4],
                [-34.0, 28.0, 10.0, 7.0, 0.0],
                [2.0, -50.0, 9.0, 5.0, 0.0],
            ] {
                let (sin, cos) = f32::sin_cos(turn);
                let sea: Vec<[f32; 2]> = (0..18)
                    .map(|i| {
                        let (s, c) = (i as f32 * TAU / 18.0).sin_cos();
                        let y = (y + a * c * sin + b * s * cos) / 78.0;
                        let x = (x + a * c * cos - b * s * sin) / 78.0;
                        // Stay on the bright side.
                        [x.max(-bulge * (1.0 - y * y).max(0.0).sqrt()), y]
                    })
                    .collect();
                d.polygon(&sea);
            }
            d.fill((0xe9bf6c, 0.4));
        }
    });
    let t = if stage.animate { stage.seconds } else { 4.0 };
    let k = r / 78.0;
    let clouds: &[[f32; 5]] = if small {
        &[[0.0, -26.0, 0.55, 0.5, 3.0]]
    } else {
        &[[0.0, 30.0, 1.0, 0.6, 4.0], [210.0, -40.0, 0.72, 0.42, 2.6]]
    };
    for &[start, y, size, alpha, speed] in clouds {
        let x = -180.0 + (start + t * speed).rem_euclid(330.0);
        let alpha = alpha * smooth(0.0, 60.0, x + 180.0) * (1.0 - smooth(90.0, 150.0, x));
        let size = if small { size } else { size * k };
        d.at([cx + x * k.min(1.0), cy + y * k], 0.0, [size, size], |d| {
            for [x, y, width] in [
                [0.0, 0.0, 104.0],
                [-26.0, 9.0, 92.0],
                [22.0, 18.0, 84.0],
                [14.0, -9.0, 50.0],
            ] {
                d.bar([x - width / 2.0, y - 4.5], [width, 9.5], 4.75);
            }
            d.fill(if dark {
                (0x96a4d6, alpha * 0.7)
            } else {
                (0xffffff, (alpha * 1.5).min(0.9))
            });
        });
    }
}

const COBWEB: [(u32, f32); 2] = [(0x6d5f9a, 0.4), (0xa9a2d4, 0.36)];

// ---- The three layers

/// Behind the cards, which hide what passes there.
pub fn behind(season: Season, stage: &Stage) -> Drawing {
    let mut drawing = Drawing::default();
    let d = &mut drawing;
    let (w, h, t, dark) = (stage.width, stage.height, stage.time(), stage.dark);
    match season {
        Season::December { eve } => {
            if stage.animate {
                snowfall(d, stage);
            }
            if eve {
                fireworks(d, stage);
            }
        }
        Season::SpringFestival { last_night } => {
            match stage.room() {
                Room::Sides(k) => {
                    let m = stage.margin;
                    let left = [
                        [m * 0.36, 34.0 * k, 31.0 * k, 0.0],
                        [m * 0.74, 14.0 * k, 20.0 * k, 1.7],
                    ];
                    let right = [
                        [m * 0.36, 56.0 * k, 31.0 * k, 2.6],
                        [m * 0.74, 26.0 * k, 20.0 * k, 4.0],
                    ];
                    if stage.bar > 0.0 {
                        let y = stage.bar + 12.0 * k;
                        pole(d, y, k, &left, t, dark);
                        d.at([w, 0.0], 0.0, [-1.0, 1.0], |d| {
                            pole(d, y, k, &right, t, dark)
                        });
                    } else {
                        for [x, cord, r, phase] in left {
                            lantern(d, [x, 0.0], cord, r, t, phase, dark);
                        }
                        for [x, cord, r, phase] in right {
                            lantern(d, [w - x, 0.0], cord, r, t, phase, dark);
                        }
                    }
                }
                Room::Corner => {
                    let y = stage.header - 39.0;
                    pole(d, y, 0.7, &[[44.0, 4.0, 12.5, 0.0]], t, dark);
                }
                Room::Nowhere => {}
            }
            if !stage.animate {
            } else if last_night {
                let mut lanterns = Vec::new();
                Drift {
                    seed: 31,
                    count: stage.count(62000.0, 7, 24),
                    speed: [-9.0, -24.0],
                    wind: 2.5,
                    sway: 12.0,
                    pad: 70.0,
                }
                .each(stage, |mote| lanterns.push(mote));
                lanterns.sort_by(|a, b| a.depth.total_cmp(&b.depth));
                for Mote {
                    at, depth, phase, ..
                } in lanterns
                {
                    let alpha = 0.42 + depth * 0.5;
                    sky_lantern(d, at, 5.0 + depth * 13.0, alpha, t, phase);
                }
            } else {
                Drift {
                    seed: 5,
                    count: stage.count(24000.0, 14, 60),
                    speed: [20.0, 46.0],
                    wind: 3.0,
                    sway: 18.0,
                    pad: 20.0,
                }
                .each(stage, |m| {
                    let red = if m.own > 0.5 { 0xe23b45 } else { 0xf4646a };
                    let flat = turned(t * (1.1 + m.own) + m.phase, 0.2);
                    paper(
                        d,
                        m.at,
                        m.phase + t * (m.own - 0.5) * 1.6,
                        [6.4 + m.depth * 2.8, (3.6 + m.depth * 2.0) * flat],
                        (red, 0.5 + m.depth * 0.45),
                    );
                });
                let gold = if dark { 0xffd978 } else { 0xcf952a };
                Drift {
                    seed: 6,
                    count: stage.count(21000.0, 16, 68),
                    speed: [8.0, 20.0],
                    wind: 2.0,
                    sway: 22.0,
                    pad: 20.0,
                }
                .each(stage, |m| {
                    let shine = 0.5 + 0.5 * (t * (1.6 + m.own * 1.5) + m.phase).sin();
                    let alpha = (0.14 + 0.8 * shine * shine) * (0.55 + m.depth * 0.45);
                    glint(d, m.at, 1.8 + m.depth * 2.6 + shine * 1.4, (gold, alpha));
                });
            }
        }
        Season::Blossom => {
            let pink = pink(dark);
            let wood = if dark { 0x7d6170 } else { 0x8a6560 };
            branch(d, stage, false, wood, |d, at, own, i| {
                if i % 4 == 3 {
                    d.at(at, own * 6.0, [4.5, 4.5], |d| {
                        d.ellipse([0.0; 2], [0.7, 1.0]);
                        d.fill(pink.back);
                    });
                } else {
                    let turn = own * 6.0 + (t * 0.8 + i as f32).sin() * 0.06;
                    blossom(d, at, 9.5 + own * 6.0, turn, &pink);
                }
            });
            if stage.animate {
                Drift {
                    seed: 11,
                    count: stage.count(21000.0, 16, 68),
                    speed: [15.0, 34.0],
                    wind: -9.0,
                    sway: 26.0,
                    pad: 20.0,
                }
                .each(stage, |m| {
                    petal(
                        d,
                        m.at,
                        3.4 + m.depth * 4.2,
                        m.phase + m.sway * 1.1 + t * (m.own - 0.5) * 0.7,
                        t * (0.7 + m.own * 0.9) + m.phase,
                        &pink,
                        0.5 + m.depth * 0.48,
                    );
                });
            }
        }
        Season::Summer => {
            let narrow = !matches!(stage.room(), Room::Sides(_));
            grass(d, stage, if narrow { 86.0 } else { 150.0 });
            if dark {
                if stage.animate {
                    fireflies(d, stage);
                }
            } else {
                let stalks: &[[f32; 2]] = if narrow {
                    &[[24.0, 112.0], [w - 140.0, 90.0]]
                } else {
                    let m = stage.margin;
                    &[
                        [m * 0.21, 188.0],
                        [m * 0.49, 148.0],
                        [m * 0.76, 206.0],
                        [w - m - 102.0, 164.0],
                    ]
                };
                for &[x, height] in stalks {
                    dandelion(d, [x, h], height, t);
                }
                if stage.animate {
                    Drift {
                        seed: 41,
                        count: stage.count(36000.0, 10, 38),
                        speed: [-5.0, -15.0],
                        wind: 13.0,
                        sway: 20.0,
                        pad: 20.0,
                    }
                    .each(stage, |m| {
                        let turn = 0.35 + m.sway * 0.22 + (m.own - 0.5) * 0.4;
                        seed(d, m.at, 7.0 + m.depth * 7.0, turn, 0.4 + m.depth * 0.5);
                    });
                }
            }
        }
        Season::MidAutumn { day } => {
            moon(d, stage, day);
            if stage.animate {
                Drift {
                    seed: 51,
                    count: stage.count(22000.0, 16, 64),
                    speed: [13.0, 30.0],
                    wind: 4.0,
                    sway: 16.0,
                    pad: 20.0,
                }
                .each(stage, |m| {
                    let turn = m.phase + t * (m.own - 0.5) * 1.4;
                    let alpha = 0.45 + m.depth * 0.5;
                    osmanthus(d, m.at, 2.1 + m.depth * 2.0, turn, dark, alpha);
                });
            }
        }
        Season::Autumn => {
            let wood = if dark { 0x75594f } else { 0x86604c };
            branch(d, stage, true, wood, |d, node, own, i| {
                // Each leaf hangs by the end of its stem and swings around it.
                let sway = (t * 0.9 + i as f32).sin() * 0.08;
                let mut hang = |r: f32, turn: f32, colours| {
                    let (sin, cos) = turn.sin_cos();
                    let stem = MAPLE_STEM * r;
                    let centre = [node[0] + stem * sin, node[1] - stem * cos];
                    maple(d, centre, r, turn, 0.25, colours, 1.0);
                };
                let turn = PI * 0.88 + own * 0.6 + sway;
                if i % 2 == 1 {
                    let side = if own > 0.5 { -1.0 } else { 1.0 };
                    let turn = turn + side * (0.75 + own * 0.3);
                    hang(9.0 + own * 5.0, turn, MAPLE[(i + 2) % 4]);
                }
                hang(12.0 + own * 7.0, turn, MAPLE[i % 4]);
            });
            if stage.animate {
                Drift {
                    seed: 61,
                    count: stage.count(40000.0, 10, 38),
                    speed: [20.0, 40.0],
                    wind: 11.0,
                    sway: 40.0,
                    pad: 20.0,
                }
                .each(stage, |m| {
                    let r = 6.5 + m.depth * 7.0;
                    let turn = m.phase + m.sway * 1.3 + t * (m.own - 0.5) * 0.5;
                    let tilt = t * (0.5 + m.own * 0.8) + m.phase;
                    let alpha = 0.6 + m.depth * 0.4;
                    if m.index % 3 == 1 {
                        let colours = GINKGO[m.index % 2];
                        ginkgo(d, m.at, r * 0.92, turn, tilt, colours, alpha);
                    } else {
                        maple(d, m.at, r, turn, tilt, MAPLE[m.index % 4], alpha);
                    }
                });
            }
        }
        Season::Halloween => haunted(d, stage),
    }
    drawing
}

/// Flakes fade before a card's snow, so its edge never blends against one passing by.
fn snowfall(d: &mut Drawing, stage: &Stage) {
    let mut random = Random(0x5a17_2efd);
    let (w, h, t) = (stage.width, stage.height, stage.seconds);
    let colour = if stage.dark { 0xeff8ff } else { 0x94afd2 };
    for _ in 0..stage.count(7900.0, 16, 160) {
        let depth = random.next();
        let phase = random.next() * TAU;
        let sway = (t * (0.55 + random.next() * 0.6) + phase).sin();
        let wind = 6.0 * t + (9.0 + depth * 8.0) * sway;
        let x = (w * random.next() + wind).rem_euclid(w + 6.0) - 3.0;
        let speed = 24.0 + depth * 31.0 + random.next() * 10.0;
        let y = (h * random.next() + t * speed) % (h + 6.0) - 3.0;
        let r = 0.8 + depth * 1.45;
        let mut alpha = 0.28 + depth * 0.54;
        for card in stage.cards.iter().flatten() {
            if (card.x..=card.x + card.width).contains(&x) && y <= card.y + 4.0 {
                alpha *= ((card.y - y - r - 9.0) / 5.0).clamp(0.0, 1.0);
            }
        }
        if alpha > 0.0 {
            d.dot([x, y], r, colour, alpha);
        }
    }
}

/// Rockets that climb and burst, a few at a time and always somewhere else.
fn fireworks(d: &mut Drawing, stage: &Stage) {
    const COLOURS: [[(u32, u32); 2]; 5] = [
        [(0xffd76e, 0xc98a12), (0xff8a5c, 0xd9552b)],
        [(0xff6f86, 0xd8385a), (0xffd9a0, 0xd08a2a)],
        [(0x7fd8ff, 0x2a86c9), (0xe4f6ff, 0x5b7fd0)],
        [(0xc79bff, 0x7a45cf), (0xff9be0, 0xc23f98)],
        [(0x8df0b0, 0x23965a), (0xfff0a6, 0xb98f1c)],
    ];
    const CLIMB: f32 = 0.9;
    const BURST: f32 = 2.1;
    let (w, h) = (stage.width, stage.height);
    let largest = (w.min(h) * 0.17).clamp(52.0, 128.0);
    let sides = matches!(stage.room(), Room::Sides(_));
    let slots = if w < 700.0 { 3 } else { 5 };
    for slot in 0..slots {
        let period = 3.7 + slot as f32 * 0.43;
        let clock = stage.seconds / period + slot as f32 * 0.37;
        // With reduced motion, opened and standing still.
        let (round, age) = if stage.animate {
            (clock.floor(), clock.fract() * period - CLIMB)
        } else {
            (0.0, 0.62)
        };
        let mut random = Random(977 * (slot + 1) + 7919 * (round as u32 % 65536));
        random.next();
        // Mostly beside the cards, where there is room.
        let across = if sides && random.next() < 0.7 {
            let x = stage.margin * mix(0.2, 0.85, random.next());
            if (slot + round as u32) % 2 == 0 {
                x
            } else {
                w - x
            }
        } else {
            w * mix(0.1, 0.9, random.next())
        };
        let up = if slot == 0 && !sides {
            stage.header * mix(0.35, 0.7, random.next())
        } else {
            h * mix(0.1, 0.72, random.next())
        };
        let size = largest * mix(0.6, 1.0, random.next());
        let pair = random.pick(&COLOURS);
        let turn = random.next() * TAU;
        let double = random.next() > 0.4;
        let [first, second] = pair.map(|(dark, light)| if stage.dark { dark } else { light });
        if age < 0.0 {
            // The rocket slows down as it climbs.
            let left = -age / CLIMB;
            let y = up + left * left * size * 2.6;
            let tail = 10.0 + 26.0 * left;
            d.move_to(across, y);
            d.line_to(across, y + tail);
            d.stroke(1.6, (first, 0.75 * smooth(1.0, 0.8, left)));
            d.dot([across, y], 1.8, first, smooth(1.0, 0.8, left));
            continue;
        }
        if age > BURST {
            continue;
        }
        let u = age / BURST;
        // Standing still behind text for a whole day, they have to be faint.
        let calm = if stage.animate || sides { 1.0 } else { 0.35 };
        let fade = calm * (1.0 - smooth(0.45, 1.0, u));
        d.glow(
            [across, up],
            size * mix(0.7, 1.5, u),
            first,
            calm * (if stage.dark { 0.5 } else { 0.28 }) * (1.0 - smooth(0.0, 0.5, u)),
        );
        // Where a spark is, that flies to `reach` and then sinks.
        let spark = |angle: f32, reach: f32, age: f32| {
            let age = age.max(0.0);
            let r = reach * (1.0 - (-3.4 * age).exp());
            let (sin, cos) = angle.sin_cos();
            [across + cos * r, up + sin * r + 13.0 * age * age]
        };
        let rings: &[(f32, usize, u32)] = if double {
            &[(1.0, 44, first), (0.6, 26, second)]
        } else {
            &[(1.0, 56, first)]
        };
        for &(share, count, colour) in rings {
            for i in 0..count {
                let angle = turn + i as f32 / count as f32 * TAU + (random.next() - 0.5) * 0.3;
                let reach = size * share * mix(0.6, 1.06, random.next().sqrt());
                let [x0, y0] = spark(angle, reach, age - 0.2 - 0.25 * u);
                let [x1, y1] = spark(angle, reach, age);
                d.move_to(x0, y0);
                d.line_to(x1, y1);
            }
            d.stroke(mix(2.2, 1.2, u), (colour, 0.95 * fade));
        }
    }
}

fn firefly(d: &mut Drawing, at: [f32; 2], reach: f32, light: f32) {
    d.glow(at, reach, 0xd6ff6e, 0.62 * light);
    d.glow(at, reach * 0.4, 0xffec8c, 0.9 * light);
}

fn fireflies(d: &mut Drawing, stage: &Stage) {
    let mut random = Random(23);
    let t = stage.seconds;
    for _ in 0..stage.count(38000.0, 12, 40) {
        let (a, b) = (random.next() * TAU, random.next() * TAU);
        let (own, depth) = (random.next(), random.next());
        let x = stage.width * random.next()
            + (t * (0.13 + own * 0.1) + a).sin() * 70.0
            + (t * 0.51 + b).sin() * 18.0;
        let y = stage.height * (0.12 + 0.86 * random.next().sqrt())
            + (t * (0.17 + own * 0.08) + b).cos() * 42.0
            + (t * 0.63 + a).sin() * 12.0;
        let pulse = (t * (0.7 + own * 0.6) + a * 3.0).sin().max(0.0);
        let light = 0.08 + 0.92 * pulse * pulse;
        firefly(d, [x, y], 15.0 + depth * 17.0, light);
        d.dot([x, y], 1.2 + depth * 1.1, 0xfffbd0, 0.1 + 0.9 * light);
    }
}

fn haunted(d: &mut Drawing, stage: &Stage) {
    let (w, h, t, dark) = (stage.width, stage.height, stage.time(), stage.dark);
    let cobweb = COBWEB[usize::from(dark)];
    match stage.room() {
        Room::Sides(k) => {
            let size = 150.0 * k.min(1.1);
            let size = if stage.bar > 0.0 {
                size.min(stage.bar)
            } else {
                size
            };
            web(d, size, 0.0, cobweb);
            // The spider's thread hangs from a knot of the outer ring.
            let [x, top] = on_web(size, 2, 1.0);
            let y = top + 122.0 + (t * 0.45).sin() * 46.0;
            d.move_to(x, top);
            d.line_to(x, y);
            d.stroke(1.0, cobweb);
            let body = if dark { 0x9184c9 } else { 0x4c3d78 };
            for s in [-1.0, 1.0] {
                for j in 0..4 {
                    let j = j as f32;
                    let step = (t * 3.0 + j).sin() * 0.8;
                    d.move_to(x + s * 3.0, y + 3.0 + j * 1.6);
                    d.quad_to(
                        x + s * (10.0 + j),
                        y - 5.0 + j * 4.4 + step,
                        x + s * (12.0 + (j % 3.0) * 1.5),
                        y + 3.0 + j * 5.0 + step,
                    );
                }
            }
            d.stroke(1.5, body);
            d.ellipse([x, y + 7.0], [5.6, 6.6]);
            d.ellipse([x, y], [3.4; 2]);
            d.fill(body);
        }
        Room::Corner => web(d, 72.0, 0.0, cobweb),
        Room::Nowhere => web(d, 34.0, 0.0, cobweb),
    }
    for (shift, alpha) in [(0.0, 0.2), (400.0, 0.15)] {
        let mut x = 0.0;
        d.move_to(0.0, h);
        while x <= w + 20.0 {
            let wave = (x * 0.006 + t * 0.12 + shift).sin() * 26.0
                + (x * 0.015 - t * 0.09 + shift).sin() * 12.0;
            d.line_to(x, h - 78.0 - wave);
            x += 20.0;
        }
        d.line_to(w + 20.0, h);
        d.fill(Paint {
            top: (0x7a58be, 0.0),
            bottom: (0x7a58be, alpha * if dark { 1.3 } else { 0.9 }),
        });
    }
    if !stage.animate {
        return;
    }
    // The ghost peeks over one card after another; the card hides the rest of it.
    let turn = (t / 15.0) as usize;
    let narrow = !matches!(stage.room(), Room::Sides(_));
    let index = if narrow {
        1 + turn % 3
    } else {
        [0, 2, 1, 3][turn % 4]
    };
    if let Some(card) = stage.cards[index] {
        let u = (t / 15.0).fract();
        let up = smooth(0.08, 0.2, u) * (1.0 - smooth(0.62, 0.72, u));
        let r = if narrow { 17.0 } else { 23.0 };
        if up > 0.0 {
            let x = card.x + card.width * [0.55, 0.62, 0.42, 0.5][turn % 4];
            ghost(d, [x, card.y + r * 1.7 - up * r * 2.0], r, t, dark);
        }
    }
    Drift {
        seed: 71,
        count: stage.count(36000.0, 10, 40),
        speed: [-10.0, -26.0],
        wind: 3.0,
        sway: 14.0,
        pad: 20.0,
    }
    .each(stage, |m| {
        let alpha = 0.25 + 0.55 * (0.5 + 0.5 * (t * 3.0 + m.phase).sin());
        d.dot(m.at, 0.8 + m.depth * 1.1, 0xff9a3c, alpha);
    });
    let colours = if dark {
        [0x7361b4, 0x8f7ad6, 0xa592ea]
    } else {
        [0x6a589c, 0x54437f, 0x463668]
    };
    let mut random = Random(83);
    for i in 0..if narrow { 5 } else { 9 } {
        let depth = random.next();
        let way = if random.next() > 0.5 { 1.0 } else { -1.0 };
        let phase = random.next() * TAU;
        let height = 0.07 + 0.62 * random.next();
        let speed = way * (34.0 + depth * 42.0);
        let x = (w * random.next() + speed * t).rem_euclid(w + 120.0) - 60.0;
        let y = h * height + (t * 0.8 + phase).sin() * 34.0 + (t * 2.1 + phase).sin() * 9.0;
        // Beating wings, held still while it glides.
        let glide = smooth(0.55, 0.8, (t * 0.7 + phase).sin());
        let flap = mix((t * (13.0 - depth * 4.0) + phase).sin(), 0.35, glide);
        let turn = way * (0.08 + 0.12 * (t * 0.8 + phase).cos());
        let r = 12.0 + depth * 19.0;
        bat(d, [x, y], r, flap, turn, colours[i % 3], depth > 0.45);
    }
}

/// What lies still on a card's top edge, relative to the card.
pub fn tops(season: Season, card: u8, width: f32, dark: bool) -> Drawing {
    let mut drawing = Drawing::default();
    let d = &mut drawing;
    let index = u32::from(card);
    match season {
        Season::December { .. } => {
            let width = width - 18.0;
            if width <= 0.0 {
                return drawing;
            }
            let steps = ((width / 4.0).ceil() as usize).clamp(2, 512);
            let phase = card as f32 * 2.4;
            d.move_to(9.0, -1.0);
            // Snow, tapered inside the card's rounded corners.
            for i in 1..=steps {
                let x = width * i as f32 / steps as f32;
                let edge = (x.min(width - x) / 16.0).clamp(0.0, 1.0);
                let hill = (x * 0.043 + phase).sin() * 1.25
                    + (x * 0.108 - phase).cos() * 0.68
                    + (x * 0.26 + phase).sin() * 0.28;
                let height = (4.0 + hill) * (edge * (2.0 - edge)).sqrt();
                d.line_to(9.0 + x, -1.0 - height);
            }
            d.fill((if dark { 0xdceafb } else { 0xadcae7 }, 0.96));
        }
        Season::SpringFestival { .. } => scatter(index + 3, width, 5.4, |x, density, random| {
            let colour = if random.next() > 0.84 {
                if dark { 0xffd36b } else { 0xd99d2e }
            } else {
                random.pick(&[0xd92f3e, 0xf0555b, 0xb9243a])
            };
            let y = -0.6 - random.next() * density * 3.4;
            let turn = (random.next() - 0.5) * 0.95;
            paper(d, [x, y], turn, [6.5, 2.7], (colour, 1.0));
        }),
        Season::Blossom => {
            let pink = pink(dark);
            scatter(index + 20, width, 17.0, |x, _, random| {
                if random.next() > 0.88 {
                    blossom(d, [x, -4.0], 6.2, random.next() * 6.0, &pink);
                } else {
                    let y = -2.0 - random.next() * 2.0;
                    let r = 4.0 + random.next() * 1.8;
                    let turn = random.next() * TAU;
                    let tilt = if random.next() > 0.35 { 0.0 } else { PI };
                    d.at([x, y], 0.0, [1.0, 0.62], |d| {
                        petal(d, [0.0; 2], r, turn, tilt, &pink, 1.0)
                    });
                }
            });
        }
        Season::Summer => {
            if !dark {
                let mut random = Random(index * 97 + 5);
                for _ in 0..if width > 500.0 { 3 } else { 2 } {
                    let x = width * (0.1 + 0.8 * random.next());
                    seed(d, [x - 5.0, -4.0], 8.0, 1.15 + random.next() * 0.3, 1.0);
                }
            }
        }
        Season::MidAutumn { .. } => scatter(index + 40, width, 24.0, |x, density, random| {
            let bunch = 1 + (random.next() * (1.0 + density * 4.5)) as usize;
            for _ in 0..bunch {
                let x = x + (random.next() - 0.5) * bunch as f32 * 4.4;
                let y = -1.6 - random.next() * bunch.min(3) as f32 * 2.1;
                let r = 2.7 + random.next() * 1.1;
                osmanthus(d, [x, y], r, random.next() * TAU, dark, 1.0);
            }
        }),
        Season::Autumn => scatter(index + 60, width, 10.5, |x, density, random| {
            let r = 6.2 + random.next() * 3.6;
            let y = -2.0 - random.next() * density * 5.0;
            let ginkgo_leaf = random.next() > 0.66;
            let turn = random.next() * TAU;
            d.at([x, y], 0.0, [1.0, 0.66], |d| {
                if ginkgo_leaf {
                    ginkgo(d, [0.0; 2], r * 0.9, turn, 0.2, random.pick(&GINKGO), 1.0);
                } else {
                    maple(d, [0.0; 2], r, turn, 0.2, random.pick(&MAPLE), 1.0);
                }
            });
        }),
        Season::Halloween => {
            if card == 1 {
                d.at([width, 0.0], 0.0, [-1.0, 1.0], |d| {
                    web(d, 44.0, 7.0, COBWEB[usize::from(dark)])
                });
            }
        }
    }
    drawing
}

/// What moves on top of the cards, for a season that has any.
pub fn live(season: Season, stage: &Stage) -> Drawing {
    let mut drawing = Drawing::default();
    let d = &mut drawing;
    let t = stage.time();
    match season {
        Season::Halloween => {
            let mut put =
                |card: usize, from_right: bool, x: f32, r: f32, phase: f32, grin: bool| {
                    if let Some(card) = stage.cards[card] {
                        let x = card.x + if from_right { card.width - x } else { x };
                        pumpkin(d, [x, card.y + 1.5], r, t, phase, grin);
                    }
                };
            put(0, true, 74.0, 9.5, 2.0, false);
            put(0, true, 46.0, 15.0, 0.0, true);
            put(2, false, 34.0, 13.0, 4.0, true);
            put(3, true, 36.0, 11.0, 5.0, true);
        }
        // One or more settle on each card, breathe, then lift off.
        Season::Summer if stage.dark => {
            for (i, card) in stage.cards.iter().enumerate() {
                let Some(card) = card else { continue };
                for j in 0..if card.width > 500.0 { 3 } else { 1 } {
                    let mut random = Random(i as u32 * 131 + j * 17 + 3);
                    random.next();
                    let start = random.next();
                    let u = if stage.animate {
                        (t / 13.0 + start).fract()
                    } else {
                        0.3
                    };
                    let up = smooth(0.8, 1.0, u);
                    let landed = smooth(0.0, 0.1, u);
                    let x = card.x
                        + card.width * (0.08 + 0.84 * random.next())
                        + (u * 40.0).sin() * 6.0 * up
                        + (1.0 - landed) * 22.0;
                    let y = card.y - 2.2 - up * 46.0 - (1.0 - landed) * 30.0;
                    let breath = (u * 34.0).sin().max(0.0);
                    let light =
                        (0.35 + 0.65 * breath * breath) * landed * (1.0 - smooth(0.92, 1.0, u));
                    firefly(d, [x, y], 20.0, light);
                    d.dot([x, y], 1.7, 0xfffbd0, light);
                }
            }
        }
        _ => {}
    }
    drawing
}

impl Season {
    /// Whether [`live`] draws anything.
    pub fn lives_on_cards(self, dark: bool) -> bool {
        matches!(self, Self::Halloween) || (self == Self::Summer && dark)
    }

    /// Whether [`behind`] depends on where the cards are.
    pub fn follows_cards(self) -> bool {
        matches!(self, Self::Halloween | Self::December { .. })
    }
}
