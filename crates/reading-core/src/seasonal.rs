//! Local civil dates, Home snow geometry (logical pixels), and pixel-art mascot overlay.
use crate::mascot::DESIGNS;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Effects {
    pub snow: bool,
    pub hat: bool,
}

impl Effects {
    pub fn on(month: u8, day: u8, enabled: bool) -> Self {
        let december = enabled && month == 12 && (1..=31).contains(&day);
        Self {
            snow: december,
            hat: december,
        }
    }
}

pub const MAX_FLAKES: usize = 160;

/// Reproducible trajectories, independent of frame rate. Each flake wraps below
/// the viewport. The opaque cards occlude the fall at their actual top edges.
pub fn flakes(width: f32, height: f32, seconds: f32) -> impl ExactSizeIterator<Item = [f32; 4]> {
    let count = ((width * height / 7900.0) as usize).clamp(16, MAX_FLAKES);
    let mut seed = 0x5a17_2efd_u32;
    let mut sample = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.0
    };
    (0..count).map(move |_| {
        let depth = sample();
        let phase = sample() * std::f32::consts::TAU;
        let sway = (seconds * (0.55 + sample() * 0.6) + phase).sin();
        let wind = 6.0 * seconds + (9.0 + depth * 8.0) * sway;
        let x = (width * sample() + wind).rem_euclid(width + 6.0) - 3.0;
        let speed = 24.0 + depth * 31.0 + sample() * 10.0;
        let y = (height * sample() + seconds * speed) % (height + 6.0) - 3.0;
        [x, y, 0.8 + depth * 1.45, 0.28 + depth * 0.54]
    })
}

/// A fixed dusting of snow, tapered inside the card's rounded corners.
pub fn ridge(width: f32, card: u8) -> Vec<f32> {
    let steps = ((width / 4.0).ceil() as usize).clamp(2, 512);
    let phase = card as f32 * 2.4;
    (0..=steps)
        .map(|i| {
            let x = width * i as f32 / steps as f32;
            let edge = (x.min(width - x) / 16.0).clamp(0.0, 1.0);
            let hill = (x * 0.043 + phase).sin() * 1.25
                + (x * 0.108 - phase).cos() * 0.68
                + (x * 0.26 + phase).sin() * 0.28;
            (4.0 + hill) * (edge * (2.0 - edge)).sqrt()
        })
        .collect()
}

// Centre of the brim and its bottom edge in the 70×78 source frames, in
// design-number order. Day and night sheets share the same face placement.
const BRIMS: [(u8, u8); DESIGNS as usize] = [
    (31, 28),
    (35, 25),
    (34, 24),
    (35, 25),
    (35, 25),
    (35, 25),
    (36, 25),
    (36, 25),
    (36, 25),
    (36, 25),
    (36, 25),
    (34, 26),
    (35, 26),
    (38, 29),
    (36, 24),
    (44, 26),
    (36, 28),
    (38, 28),
    (35, 29),
    (35, 29),
    (34, 28),
    (42, 27),
    (36, 27),
    (36, 27),
    (40, 29),
    (34, 28),
    (36, 28),
    (39, 27),
    (39, 27),
    (36, 27),
    (36, 28),
    (36, 27),
    (37, 28),
    (42, 27),
    (39, 26),
    (40, 25),
    (36, 28),
    (38, 27),
    (38, 27),
    (40, 27),
    (37, 28),
    (38, 27),
    (35, 28),
    (40, 27),
    (38, 27),
    (40, 27),
    (36, 27),
    (39, 27),
];

const HAT: [&str; 23] = [
    "              #######",
    "           ###rrrrrrr###",
    "         ##rhhhhrrrrrrrr##",
    "        #rhhhhrrrrrrrrrrrr#",
    "       #rhhhrrrrrrrrrrrrrrr#",
    "      #rhhrrrrrrrrrrrrrrrrrr#",
    "     #rhhrrrrrrrrrrrrrrrsrrrr#",
    "     #rhrrrrrrrrrrrrrrrs#srrr#",
    "    #rhhrrrrrrrrrrrrrrrs##srrr#",
    "    #rhrrrrrrrrrrrrrrrrrs##srr#",
    "   #rhhrrrrrrrrrrrrrrrrrs# ######",
    "   #rhrrrrrrrrrrrrrrrrrrrs##wwwww#",
    "  #rhhrrrrrrrrrrrrrrrrrrrs#wwwwwww#",
    "  #rhrrrrrrrrrrrrrrrrrrrss#wwwwwww#",
    "  #rrrssssssssssssssssssss#wwwwwwb#",
    "  #sss##################ss#bwwwbbb#",
    " ######wwwwwwwwwwwwwwww####bbbbb#",
    "#wwwwwwwwwwwwwwwwwwwwwwwww######",
    "#wwwwwwwwwwwwwwwwwwwwwwwwwww#",
    "#wwwwwwwwwwwwwwwwwwwwwwwwwwb#",
    "#bwwwwbbbbbbbbbbbbbbwwwbbbbb#",
    " #bbbb##################bbb#",
    "  ####                  ###",
];

pub const HAT_WIDTH: usize = 35;
pub const HAT_HEIGHT: usize = HAT.len();

pub fn hat_origin(design: u8, frame: usize) -> (u8, u8) {
    let (x, y) = BRIMS[design.clamp(1, DESIGNS) as usize - 1];
    // The original flutist sways down, designs 2–11 keep their heads still,
    // and the later sheets lift the face one pixel in the middle of the loop.
    let top = match (design, frame % crate::mascot::FRAMES) {
        (1, 1..=6) => y - 21,
        (12.., 4..=7) => y - 23,
        _ => y - 22,
    };
    (x - 14, top)
}

pub fn hat_rgba() -> Vec<u8> {
    let mut pixels = vec![0; HAT_WIDTH * HAT_HEIGHT * 4];
    for (y, row) in HAT.iter().enumerate() {
        for (x, c) in row.bytes().enumerate() {
            let rgba = match c {
                b'#' => [48, 28, 48, 255],
                b'h' => [255, 115, 105, 255],
                b'r' => [222, 42, 63, 255],
                b's' => [156, 23, 55, 255],
                b'w' => [255, 253, 246, 255],
                b'b' => [202, 217, 240, 255],
                _ => continue,
            };
            let offset = (y * HAT_WIDTH + x) * 4;
            pixels[offset..offset + 4].copy_from_slice(&rgba);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annual_calendar_and_opt_out() {
        for month in 1..=12 {
            for day in 1..=31 {
                let on = Effects::on(month, day, true);
                assert_eq!(on.snow, month == 12);
                assert_eq!(on.hat, month == 12);
                assert_eq!(Effects::on(month, day, false), Effects::default());
            }
        }
    }

    #[test]
    fn art_fits_every_design_and_frame() {
        assert!(HAT.iter().all(|row| row.len() <= HAT_WIDTH));
        assert_eq!(hat_rgba().len(), HAT_WIDTH * HAT_HEIGHT * 4);
        for design in 1..=DESIGNS {
            for frame in 0..12 {
                let (x, y) = hat_origin(design, frame);
                assert!(x as usize + HAT_WIDTH <= crate::mascot::FRAME_W as usize);
                assert!(y as usize + HAT_HEIGHT <= 32);
            }
        }
    }

    #[test]
    fn snow_is_bounded_and_tapers_at_both_ends() {
        for w in [300.0, 1200.0, 7680.0] {
            let heights = ridge(w, 2);
            assert_eq!(heights[0], 0.0);
            assert_eq!(*heights.last().unwrap(), 0.0);
            assert!(heights.iter().all(|y| (0.0..6.3).contains(y)));
            for t in [0.0, 1.0, 86400.0] {
                let field = flakes(w, 2160.0, t);
                assert!(field.len() <= MAX_FLAKES);
                for [x, y, r, a] in field {
                    assert!((-3.0..=w + 3.0).contains(&x) && (-3.0..=2163.0).contains(&y));
                    assert!(r < 3.0 && a <= 1.0);
                }
            }
        }
    }
}
