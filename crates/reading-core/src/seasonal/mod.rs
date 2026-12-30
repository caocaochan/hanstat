//! What decorates Home and the mascot at which time of the year. Both apps take
//! the calendar, the scenes and the pixel-art headwear from here and only paint them.
mod drawing;
mod hats;
mod scene;

pub use drawing::{Dot, Drawing, Glow, Paint, Shape};
pub use scene::{Card, Stage, behind, live, tops};

use crate::mascot::DESIGNS;
use hats::Hat;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Season {
    /// New Year's Eve to the Lantern Festival, whose night has sky lanterns.
    SpringFestival {
        last_night: bool,
    },
    Blossom,
    Summer,
    /// Days of the week before the festival: 0 is a half moon, 7 the festival itself.
    MidAutumn {
        day: u8,
    },
    Autumn,
    Halloween,
    /// Snow, and fireworks on New Year's Eve.
    December {
        eve: bool,
    },
}

/// The first day of the lunar year and the 15th of its eighth month, from 2027 on:
/// (month, day, month, day). Made with .NET's `ChineseLunisolarCalendar`; where ICU
/// differs (2027 and 2030) the Hong Kong Observatory's tables confirm these days.
const LUNAR_FROM: i16 = 2027;
#[rustfmt::skip]
const LUNAR: [(u8, u8, u8, u8); 74] = [
    (2, 6, 9, 15),
    (1, 26, 10, 3),
    (2, 13, 9, 22),
    (2, 3, 9, 12),
    (1, 23, 10, 1),
    (2, 11, 9, 19),
    (1, 31, 9, 8),
    (2, 19, 9, 27),
    (2, 8, 9, 16),
    (1, 28, 10, 4),
    (2, 15, 9, 24),
    (2, 4, 9, 13),
    (1, 24, 10, 2),
    (2, 12, 9, 20),
    (2, 1, 9, 10),
    (1, 22, 9, 28),
    (2, 10, 9, 17),
    (1, 30, 10, 5),
    (2, 17, 9, 25),
    (2, 6, 9, 15),
    (1, 26, 10, 4),
    (2, 14, 9, 22),
    (2, 2, 9, 11),
    (1, 23, 9, 30),
    (2, 11, 9, 19),
    (2, 1, 9, 7),
    (2, 19, 9, 26),
    (2, 8, 9, 16),
    (1, 28, 10, 5),
    (2, 15, 9, 24),
    (2, 4, 9, 13),
    (1, 24, 10, 2),
    (2, 12, 9, 21),
    (2, 2, 9, 9),
    (1, 21, 9, 28),
    (2, 9, 9, 17),
    (1, 29, 10, 6),
    (2, 17, 9, 25),
    (2, 5, 9, 15),
    (1, 26, 10, 3),
    (2, 14, 9, 23),
    (2, 3, 9, 11),
    (1, 23, 9, 29),
    (2, 11, 9, 19),
    (1, 31, 9, 8),
    (2, 19, 9, 26),
    (2, 7, 9, 16),
    (1, 27, 10, 5),
    (2, 15, 9, 24),
    (2, 5, 9, 12),
    (1, 24, 10, 1),
    (2, 12, 9, 20),
    (2, 2, 9, 10),
    (1, 22, 9, 28),
    (2, 9, 9, 17),
    (1, 29, 10, 6),
    (2, 17, 9, 26),
    (2, 6, 9, 14),
    (1, 26, 10, 3),
    (2, 14, 9, 22),
    (2, 3, 9, 11),
    (1, 24, 9, 29),
    (2, 10, 9, 18),
    (1, 30, 9, 8),
    (2, 18, 9, 27),
    (2, 7, 9, 16),
    (1, 27, 10, 5),
    (2, 15, 9, 24),
    (2, 5, 9, 13),
    (1, 25, 9, 30),
    (2, 12, 9, 20),
    (2, 1, 9, 9),
    (1, 21, 9, 29),
    (2, 9, 9, 18),
];

/// Days since the first of January.
fn day_of_year(year: i16, month: u8, day: u8) -> i32 {
    const BEFORE: [i32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    BEFORE[(month.clamp(1, 12) - 1) as usize] + i32::from(day) - 1 + i32::from(leap && month > 2)
}

impl Season {
    /// The season of a local civil date. Festivals of the lunar calendar come first.
    pub fn on(year: i16, month: u8, day: u8) -> Option<Self> {
        let today = day_of_year(year, month, day);
        if let Some(&(m, d, mid_m, mid_d)) = usize::try_from(year - LUNAR_FROM)
            .ok()
            .and_then(|i| LUNAR.get(i))
        {
            let since = today - day_of_year(year, m, d);
            if (-1..=14).contains(&since) {
                return Some(Self::SpringFestival {
                    last_night: since == 14,
                });
            }
            let since = today - day_of_year(year, mid_m, mid_d);
            if (-7..=0).contains(&since) {
                return Some(Self::MidAutumn {
                    day: (since + 7) as u8,
                });
            }
        }
        match (month, day) {
            (3, 20..) | (4, ..=20) => Some(Self::Blossom),
            (7 | 8, _) => Some(Self::Summer),
            (10, 25..) => Some(Self::Halloween),
            (10, 15..) | (11, _) => Some(Self::Autumn),
            (12, _) => Some(Self::December { eve: day == 31 }),
            _ => None,
        }
    }

    /// A few words beside the date on Home. `month` and `day` are those the season is for.
    pub fn greeting(self, month: u8, day: u8) -> String {
        match (self, month, day) {
            (Self::SpringFestival { last_night: false }, ..) => "Happy Spring Festival!",
            (Self::SpringFestival { last_night: true }, ..) => "Happy Lantern Festival!",
            (Self::Blossom, ..) => "Enjoy the spring blossom",
            (Self::Summer, ..) => "Enjoy the summer evenings",
            (Self::MidAutumn { day: 7.. }, ..) => "Happy Mid-Autumn Festival!",
            (Self::MidAutumn { day: 6 }, ..) => "Mid-Autumn Festival is tomorrow",
            (Self::MidAutumn { day }, ..) => {
                return format!("Mid-Autumn Festival is in {} days", 7 - day);
            }
            (Self::Autumn, ..) => "Enjoy the autumn leaves",
            (Self::Halloween, ..) => "Happy Halloween!",
            (Self::December { eve: true }, ..) => "Happy New Year's Eve!",
            (Self::December { eve: false }, ..) => "Happy holidays!",
        }
        .to_owned()
    }

    /// Two small numbers for the Android bridge.
    pub fn code(self) -> (u8, u8) {
        match self {
            Self::SpringFestival { last_night } => (0, last_night.into()),
            Self::Blossom => (1, 0),
            Self::Summer => (2, 0),
            Self::MidAutumn { day } => (3, day),
            Self::Autumn => (4, 0),
            Self::Halloween => (5, 0),
            Self::December { eve } => (6, eve.into()),
        }
    }

    pub fn from_code(kind: u8, step: u8) -> Self {
        match kind {
            0 => Self::SpringFestival {
                last_night: step != 0,
            },
            1 => Self::Blossom,
            2 => Self::Summer,
            3 => Self::MidAutumn { day: step.min(7) },
            4 => Self::Autumn,
            5 => Self::Halloween,
            _ => Self::December { eve: step != 0 },
        }
    }

    fn hat(self) -> &'static Hat {
        match self {
            Self::SpringFestival { .. } => &hats::TIGER,
            Self::Blossom => &hats::BLOSSOM,
            Self::Summer => &hats::LOTUS,
            Self::MidAutumn { .. } => &hats::RABBIT,
            Self::Autumn => &hats::MAPLE,
            Self::Halloween => &hats::WITCH,
            Self::December { .. } => &hats::SANTA,
        }
    }

    /// Width and height of the headwear in sprite pixels.
    pub fn hat_size(self) -> (usize, usize) {
        let hat = self.hat();
        (hat.width(), hat.rows.len())
    }

    /// Where the headwear's top left corner lies in a frame of the sprite.
    pub fn hat_origin(self, design: u8, frame: usize) -> (u8, i16) {
        let (x, y) = BRIMS[design.clamp(1, DESIGNS) as usize - 1];
        let (ax, ay) = self.hat().anchor;
        // The original flutist sways down, designs 2–11 keep their heads still,
        // and the later sheets lift the face one pixel in the middle of the loop.
        let y = match (design, frame % crate::mascot::FRAMES) {
            (1, 1..=6) => y + 1,
            (12.., 4..=7) => y - 1,
            _ => y,
        };
        // Tall hats can extend above the frame on the higher-set faces.
        (x - ax, i16::from(y) - i16::from(ay))
    }

    pub fn hat_rgba(self) -> Vec<u8> {
        let hat = self.hat();
        let (width, height) = self.hat_size();
        let mut pixels = vec![0; width * height * 4];
        for (y, row) in hat.rows.iter().enumerate() {
            for (x, key) in row.bytes().enumerate() {
                let Some(&(_, rgb)) = hat.palette.iter().find(|(k, _)| *k == key) else {
                    continue;
                };
                let [_, r, g, b] = rgb.to_be_bytes();
                let offset = (y * width + x) * 4;
                pixels[offset..offset + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
        pixels
    }
}

// Centre of the brim and its bottom edge in 70×78 layout units, in
// design-number order. Day and night sheets share the same face placement.
const BRIMS: [(u8, u8); DESIGNS as usize] = [
    (40, 35),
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
    (36, 15),
    (39, 14),
    (36, 14),
    (36, 14),
    (36, 15),
    (36, 15),
    // Lantern and crane, tall and chibi. Coordinates in 70×78 layout units.
    (35, 15),
    (35, 15),
    (39, 34),
    (36, 33),
    // Guqin chibi follows the original 58 IDs. The flute chibi is the new default.
    (31, 33),
    (38, 19),
    (33, 18),
];

#[cfg(test)]
mod tests;
