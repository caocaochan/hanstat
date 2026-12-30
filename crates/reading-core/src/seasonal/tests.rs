use super::*;

const DAYS: [u8; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

const ALL: [Season; 10] = [
    Season::SpringFestival { last_night: false },
    Season::SpringFestival { last_night: true },
    Season::Blossom,
    Season::Summer,
    Season::MidAutumn { day: 3 },
    Season::MidAutumn { day: 7 },
    Season::Autumn,
    Season::Halloween,
    Season::December { eve: false },
    Season::December { eve: true },
];

fn stage(width: f32, margin: f32, dark: bool, animate: bool, seconds: f32) -> Stage {
    let card = |y| {
        Some(Card {
            x: margin.max(16.0),
            y,
            width: width - 2.0 * margin.max(16.0),
            height: 160.0,
        })
    };
    Stage {
        width,
        height: 1000.0,
        dark,
        animate,
        margin,
        free_corner: true,
        bar: 0.0,
        header: 90.0,
        cards: [card(90.0), card(300.0), card(500.0), None],
        seconds,
    }
}

#[test]
fn seasons_begin_and_end_on_their_days() {
    let on = Season::on;
    assert_eq!(on(2026, 12, 28), Some(Season::December { eve: false }));
    assert_eq!(on(2027, 1, 1), None);
    // New Year's Eve, New Year's Day and the Lantern Festival of 2027.
    assert_eq!(on(2027, 2, 4), None);
    for (day, last_night) in [(5, false), (6, false), (19, false), (20, true)] {
        assert_eq!(
            on(2027, 2, day),
            Some(Season::SpringFestival { last_night })
        );
    }
    assert_eq!(on(2027, 2, 21), None);
    // The festival of 2028 is before the leap day, that of 2099 in January.
    assert_eq!(
        on(2028, 2, 9),
        Some(Season::SpringFestival { last_night: true })
    );
    assert_eq!(on(2028, 2, 10), None);
    assert_eq!(on(2027, 3, 19), None);
    assert_eq!(on(2027, 3, 20), Some(Season::Blossom));
    assert_eq!(on(2027, 4, 20), Some(Season::Blossom));
    assert_eq!(on(2027, 4, 21), None);
    assert_eq!(on(2027, 6, 30), None);
    assert_eq!(on(2027, 7, 1), Some(Season::Summer));
    assert_eq!(on(2027, 8, 31), Some(Season::Summer));
    assert_eq!(on(2027, 9, 7), None);
    assert_eq!(on(2027, 9, 8), Some(Season::MidAutumn { day: 0 }));
    assert_eq!(on(2027, 9, 15), Some(Season::MidAutumn { day: 7 }));
    assert_eq!(on(2027, 9, 16), None);
    // Mid-Autumn on 7 September begins in the last night of August.
    assert_eq!(on(2052, 8, 31), Some(Season::MidAutumn { day: 0 }));
    assert_eq!(on(2027, 10, 14), None);
    assert_eq!(on(2027, 10, 15), Some(Season::Autumn));
    assert_eq!(on(2027, 10, 24), Some(Season::Autumn));
    assert_eq!(on(2027, 10, 25), Some(Season::Halloween));
    assert_eq!(on(2027, 10, 31), Some(Season::Halloween));
    assert_eq!(on(2027, 11, 1), Some(Season::Autumn));
    assert_eq!(on(2027, 11, 30), Some(Season::Autumn));
    assert_eq!(on(2027, 12, 1), Some(Season::December { eve: false }));
    assert_eq!(on(2027, 12, 31), Some(Season::December { eve: true }));
    // Outside the table only the fixed seasons remain.
    assert_eq!(on(2101, 2, 5), None);
    assert_eq!(on(2101, 7, 5), Some(Season::Summer));
}

#[test]
fn both_festivals_come_whole_every_year() {
    for year in LUNAR_FROM..LUNAR_FROM + LUNAR.len() as i16 {
        let leap = year % 4 == 0 && year % 100 != 0;
        let (mut spring, mut autumn, mut moon) = (0, 0, 0);
        for month in 1..=12 {
            let days = DAYS[month as usize - 1] - u8::from(month == 2 && !leap);
            for day in 1..=days {
                match Season::on(year, month, day) {
                    Some(Season::SpringFestival { .. }) => spring += 1,
                    Some(Season::MidAutumn { day }) => {
                        assert_eq!(day, moon);
                        moon += 1;
                        autumn += 1;
                    }
                    _ => {}
                }
            }
        }
        assert_eq!((spring, autumn), (16, 8), "{year}");
    }
}

#[test]
fn hats_fit_every_design_and_frame() {
    use crate::mascot::{FRAME_W, FRAMES, ROW_FLUTE, source_density};
    for season in ALL {
        assert_eq!(Season::from_code(season.code().0, season.code().1), season);
        let hat = season.hat();
        assert!(
            hat.rows
                .iter()
                .flat_map(|row| row.bytes())
                .all(|key| key == b' ' || hat.palette.iter().any(|(k, _)| *k == key))
        );
        for design in 1..=DESIGNS {
            let density = i16::from(source_density(design));
            let (width, height, pixels) = season.hat_art(design);
            assert_eq!(pixels.len(), width * height * 4);
            let (middle, brim, percent) = head(design);
            for row in 0..=ROW_FLUTE {
                for frame in 0..FRAMES {
                    let (x, y) = season.hat_origin(design, row, frame);
                    // Wide brims and tall tips may reach a little out of the frame.
                    assert!(x >= -4 * density);
                    assert!(x + width as i16 <= (FRAME_W as i16 + 4) * density);
                    assert!(y >= -10 * density, "{season:?} on design {design}: {y}");
                    // The eyes begin about eight rows of a full-size hat below the brim.
                    let eyes = i16::from(brim) + (8 * percent / 100) as i16;
                    let face = 8 * percent as i16 / 100;
                    for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                        let (px, py) = (x + (i % width) as i16, y + (i / width) as i16);
                        assert!(
                            pixel[3] == 0 || py < eyes || (px - i16::from(middle)).abs() > face,
                            "{season:?} covers the face of design {design}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn hats_keep_their_art_at_full_size_and_their_colours_at_others() {
    let hat = &hats::SANTA;
    let (width, height, cells) = hat.scaled(100);
    assert_eq!((width, height), (hat.width(), hat.rows.len()));
    for (row, cells) in hat.rows.iter().zip(cells.chunks(width)) {
        assert_eq!(row.as_bytes(), cells[..row.len()].trim_ascii_end());
    }
    for percent in [130, 145, 270, 290] {
        let (w, h, cells) = hat.scaled(percent);
        assert_eq!(
            (w, h),
            (
                (width * percent).div_ceil(100),
                (height * percent).div_ceil(100)
            )
        );
        assert_eq!(cells.len(), w * h);
        for (key, _) in hat.palette {
            assert!(cells.contains(key));
        }
    }
}

/// Every hat's art and places as raw files, to lay over the sheets and look at them:
/// `HANSTAT_HATS_OUT=<folder> cargo test -p hanstat-reading-core hat_pictures -- --ignored`
#[test]
#[ignore = "Writes files for looking at"]
fn hat_pictures() {
    use crate::mascot::{FRAMES, ROW_FLUTE};
    let out = std::path::PathBuf::from(std::env::var("HANSTAT_HATS_OUT").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let mut places = String::new();
    for design in 1..=DESIGNS {
        for season in ALL {
            let kind = season.code().0;
            let (width, height, pixels) = season.hat_art(design);
            std::fs::write(out.join(format!("{design}-{kind}.rgba")), pixels).unwrap();
            places += &format!("{design} {kind} {width} {height}");
            for row in 0..=ROW_FLUTE {
                for frame in 0..FRAMES {
                    let (x, y) = season.hat_origin(design, row, frame);
                    places += &format!(" {x},{y}");
                }
            }
            places.push('\n');
        }
    }
    std::fs::write(out.join("places.txt"), places).unwrap();
}

#[test]
fn scenes_are_bounded_and_finite() {
    for season in ALL {
        for (width, margin) in [
            (380.0, 16.0),
            (900.0, 28.0),
            (1500.0, 190.0),
            (3840.0, 1360.0),
        ] {
            for dark in [false, true] {
                for seconds in [0.0, 1.0, 40.0, 86400.0] {
                    let stage = stage(width, margin, dark, true, seconds);
                    for drawing in [
                        behind(season, &stage),
                        tops(season, 1, 700.0, dark),
                        live(season, &stage),
                    ] {
                        check(&drawing, season, width);
                    }
                }
            }
        }
    }
}

fn check(drawing: &Drawing, season: Season, width: f32) {
    assert!(
        drawing.dots.len() <= 200 && drawing.glows.len() <= 100,
        "{season:?}"
    );
    assert!(
        drawing.points.len() < 20_000,
        "{season:?} {width}: {}",
        drawing.points.len()
    );
    assert!(drawing.points.iter().flatten().all(|v| v.is_finite()));
    let last = drawing.shapes.last().and_then(|shape| shape.ends.last());
    assert_eq!(last.map_or(0, |&end| end as usize), drawing.points.len());
    for (shape, contours) in drawing.contours() {
        assert!((0.0..=1.0).contains(&shape.paint.top.1));
        for contour in contours {
            assert!(contour.len() >= 2);
            if shape.ribbons {
                assert_eq!(contour.len() % 2, 0);
            }
        }
    }
}

#[test]
fn reduced_motion_stands_still_and_cards_keep_their_tops() {
    for season in ALL {
        for dark in [false, true] {
            let at = |t| stage(1500.0, 190.0, dark, false, t);
            for layer in [behind, live] {
                let (a, b) = (layer(season, &at(0.0)), layer(season, &at(9.0)));
                assert!(a.points == b.points && a.dots == b.dots && a.glows == b.glows);
            }
            assert_eq!(
                season.lives_on_cards(dark),
                !live(season, &at(0.0)).glows.is_empty()
            );
        }
        // Nothing for a card that has no width yet.
        check(&tops(season, 0, 0.0, true), season, 0.0);
    }
}

/// What hangs has to hang from something.
#[test]
fn the_thread_begins_on_the_web_and_leaves_on_the_twigs() {
    let distance = |[x, y]: [f32; 2], [a, b]: [f32; 2]| (x - a).hypot(y - b);
    for (width, margin) in [(1100.0, 100.0), (1500.0, 190.0), (2560.0, 720.0)] {
        for seconds in [0.0, 7.0] {
            let stage = stage(width, margin, true, true, seconds);
            let drawing = behind(Season::Halloween, &stage);
            let lines: Vec<Vec<&[[f32; 2]]>> = drawing
                .contours()
                .take(2)
                .map(|(_, contours)| contours.collect())
                .collect();
            let thread = lines[1][0][0];
            let knots = lines[0]
                .iter()
                .filter(|line| distance(line[line.len() - 1], thread) < 0.01);
            // The end of a spoke and of the ring's piece beside it.
            assert!(knots.count() >= 2, "{width}");

            let drawing = behind(Season::Autumn, &stage);
            let wood = drawing.shapes[0].paint;
            let twigs: Vec<[[f32; 2]; 2]> = drawing
                .contours()
                .filter(|(shape, _)| shape.paint == wood)
                .flat_map(|(_, contours)| contours.collect::<Vec<_>>())
                .flat_map(|twig| twig.windows(2).map(|pair| [pair[0], pair[1]]))
                .collect();
            let to_wood = |[x, y]: [f32; 2]| {
                let gaps = twigs.iter().map(|[[ax, ay], [bx, by]]| {
                    let (dx, dy) = (bx - ax, by - ay);
                    let along = ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy);
                    let along = along.clamp(0.0, 1.0);
                    distance([x, y], [ax + dx * along, ay + dy * along])
                });
                gaps.fold(f32::MAX, f32::min)
            };
            // The leaves of the branch come right after its 14 pieces of wood. A leaf has
            // 25 corners, and the middle one is at the end of its stem.
            let mut leaves = 0;
            for (shape, mut contours) in drawing.contours().skip(14) {
                if shape.stroke.is_some() || leaves == 30 {
                    continue;
                }
                let leaf = contours.next().unwrap();
                assert_eq!(leaf.len(), 25);
                let gap = to_wood(leaf[12]);
                assert!(gap < 1.6, "{width}: leaf {leaves} is {gap} away");
                leaves += 1;
            }
            assert_eq!(leaves, 30);
        }
    }
}

#[test]
fn greetings_name_the_day() {
    let on = |year, month, day| Season::on(year, month, day).map(|s| s.greeting(month, day));
    for (date, words) in [
        ((2027, 2, 5), "Happy Spring Festival!"),
        ((2027, 2, 20), "Happy Lantern Festival!"),
        ((2027, 9, 8), "Mid-Autumn Festival is in 7 days"),
        ((2027, 9, 14), "Mid-Autumn Festival is tomorrow"),
        ((2027, 9, 15), "Happy Mid-Autumn Festival!"),
        ((2027, 10, 31), "Happy Halloween!"),
        ((2027, 12, 25), "Happy holidays!"),
        ((2027, 12, 31), "Happy New Year's Eve!"),
    ] {
        assert_eq!(on(date.0, date.1, date.2).as_deref(), Some(words));
    }
    assert_eq!(on(2027, 1, 10), None);
}
