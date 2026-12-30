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

    /// The headwear in the size of the design's head: width, height and RGBA, in
    /// pixels of the design's sheet.
    pub fn hat_art(self, design: u8) -> (usize, usize, Vec<u8>) {
        let hat = self.hat();
        let (width, height, cells) = hat.scaled(head(design).2.into());
        let pixels = cells
            .iter()
            .flat_map(
                |key| match hat.palette.iter().find(|(known, _)| known == key) {
                    Some(&(_, rgb)) => {
                        let [_, r, g, b] = rgb.to_be_bytes();
                        [r, g, b, 255]
                    }
                    None => [0; 4],
                },
            )
            .collect();
        (width, height, pixels)
    }

    /// Where the headwear's top left corner lies in a frame of the design's sheet, in
    /// pixels of that sheet. Tall hats can reach above the frame.
    pub fn hat_origin(self, design: u8, row: u8, frame: usize) -> (i16, i16) {
        let (x, y, percent) = head(design);
        let (ax, ay) = self.hat().anchor;
        let scaled = |cells: u8| ((u32::from(cells) * u32::from(percent) + 50) / 100) as i16;
        (
            i16::from(x) - scaled(ax),
            i16::from(y) - scaled(ay) - head_lift(design, row, frame),
        )
    }
}

fn head(design: u8) -> (u8, u8, u16) {
    HEADS[design.clamp(1, DESIGNS) as usize - 1]
}

/// How far a frame draws the head above its place in the first one, in sheet pixels.
/// Measured on every row of all day and night sheets.
fn head_lift(design: u8, row: u8, frame: usize) -> i16 {
    use crate::mascot::{FRAMES, ROW_CHEER, ROW_FLUTE};
    let cheers = (ROW_CHEER..ROW_FLUTE).contains(&row);
    let lifts: [i16; FRAMES] = match (design, cheers) {
        (2..=11, true) => [0, 0, 1, 1, 1, 0, 0, 0, 1, 1, 1, 0],
        (12..=48, true) => [0, 1, 2, 2, 1, 0, 0, 1, 2, 2, 1, 0],
        (49..=54, false) => [0, 0, 0, 1, 1, 2, 2, 1, 1, 0, 0, 0],
        (49..=54, true) => [1, 2, 2, 2, 1, 0, 1, 2, 2, 2, 1, 0],
        (12..=48, false) | (55..=58, _) => [0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0],
        _ => [0; FRAMES],
    };
    lifts[frame % FRAMES]
}

/// For each design the middle between the eyes, a brim's bottom edge, and the size of the headwear
/// in percent of its drawn size: all in pixels of the design's own sheet, which has
/// one or two for each unit of the 70×78 layout (`source_density`). Day and night
/// sheets share the same face placement.
#[rustfmt::skip]
const HEADS: [(u8, u8, u16); DESIGNS as usize] = [
    (87, 70, 270), // WWX Chibi
    (35, 25, 100), // Konghou
    (34, 24, 100), // Sword
    (35, 25, 100), // Fan
    (35, 25, 100), // Spear
    (35, 25, 100), // Guqin
    (36, 25, 100), // Archer
    (36, 25, 100), // WL Classic
    (36, 25, 100), // WL Ascend
    (36, 25, 100), // WL Demon
    (36, 25, 100), // WL Purple
    (35, 26, 100), // Samurai
    (34, 28, 100), // Onmyoji
    (38, 29, 100), // Kabuto
    (36, 24, 100), // Miko
    (44, 26, 100), // Sakura
    (35, 28, 100), // Kitsune
    (39, 28, 100), // Hinako
    (35, 29, 100), // Seonbi
    (35, 29, 100), // Musa
    (34, 29, 100), // Hwarang
    (42, 28, 100), // Hwagwan
    (36, 28, 100), // Dangui
    (37, 27, 100), // Janggu
    (40, 29, 100), // Detective
    (34, 28, 100), // Knight
    (36, 28, 100), // Bard
    (40, 27, 100), // Regency
    (39, 27, 100), // Wonderland
    (36, 27, 100), // Oxford
    (36, 28, 100), // Caballero
    (36, 27, 100), // Guitarrista
    (37, 28, 100), // Navegante
    (42, 28, 100), // Flamenca
    (39, 27, 100), // Fallera
    (40, 25, 100), // Mantilla
    (36, 28, 100), // Landsknecht
    (38, 28, 100), // Komponist
    (38, 27, 100), // Wanderer
    (40, 27, 100), // Dirndl
    (37, 28, 100), // Bollenhut
    (38, 27, 100), // Märchen
    (35, 28, 100), // Mousquetaire
    (39, 27, 100), // Peintre
    (38, 27, 120), // Pâtissier
    (40, 27, 100), // Versailles
    (35, 27, 100), // Parisienne
    (39, 27, 100), // Provençale
    (72, 35, 160), // Silat
    (78, 35, 145), // Dalang
    (72, 34, 160), // Angklung
    (72, 35, 160), // Kebaya
    (72, 36, 165), // Batik
    (71, 37, 160), // Bali
    (71, 38, 140), // Hua Cheng
    (70, 38, 135), // Xie Lian
    (78, 69, 280), // Hua Cheng Chibi
    (72, 67, 290), // Xie Lian Chibi
    (59, 66, 270), // LWJ Chibi
    (77, 40, 140), // Wei Wuxian
    (66, 39, 130), // Lan Wangji
];

#[cfg(test)]
mod tests;
