//! Draws the panels a click zooms in on over a comic's pages, many to a
//! picture: `cargo run --release -p hanstat-comics --example comics_panels --
//! comic.cbz <folder for the pictures> [first page] [pages]`

use hanstat_comics::book::{Book, Input};
use hanstat_comics::{panels, picture};
use image::{Rgba, RgbaImage, imageops};
use std::path::Path;
use std::time::Instant;

const WIDTH: u32 = 300;
const HEIGHT: u32 = 440;
const COLUMNS: u32 = 6;
const ROWS: u32 = 3;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, out, rest @ ..] = args.as_slice() else {
        return Err("comics_panels <comic> <folder> [first page] [pages]".into());
    };
    let number = |i: usize| rest.get(i).and_then(|n| n.parse::<usize>().ok());
    let cache = std::env::temp_dir().join("comics-bench");
    let mut book = Book::open(Input::at(Path::new(path))?, &cache, &mut |_, _| true)?;
    let first = number(0).unwrap_or(1).max(1) - 1;
    let pages: Vec<usize> = (first..book.len())
        .take(number(1).unwrap_or(usize::MAX))
        .collect();
    let colours = [[230, 30, 60], [20, 120, 240], [20, 160, 60], [220, 130, 0]];
    let mut times = Vec::new();
    for (n, part) in pages.chunks((COLUMNS * ROWS) as usize).enumerate() {
        let mut sheet =
            RgbaImage::from_pixel(COLUMNS * WIDTH, ROWS * HEIGHT, Rgba([128, 128, 128, 255]));
        for (i, &page) in part.iter().enumerate() {
            let image = picture::on_white(picture::decode(&book.page(page)?)?);
            let start = Instant::now();
            let found = panels::frames(image.width(), image.height(), image.as_raw());
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            let scale = (WIDTH as f32 - 10.0) / image.width() as f32;
            let scale = scale.min((HEIGHT as f32 - 10.0) / image.height() as f32);
            let size = |v: u32| (v as f32 * scale) as u32;
            let mut small = imageops::thumbnail(&image, size(image.width()), size(image.height()));
            for (k, r) in found.iter().enumerate() {
                let [red, green, blue] = colours[k % colours.len()];
                let ink = Rgba([red, green, blue, 255]);
                let at = |v: f32, end: u32| ((v * scale) as u32).min(end - 1);
                let (x0, x1) = (at(r.x0, small.width()), at(r.x1, small.width()));
                let (y0, y1) = (at(r.y0, small.height()), at(r.y1, small.height()));
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        if x < x0 + 3 || x + 3 > x1 || y < y0 + 3 || y + 3 > y1 {
                            small.put_pixel(x, y, ink);
                        }
                    }
                }
            }
            let (column, row) = (i as u32 % COLUMNS, i as u32 / COLUMNS);
            let (x, y) = (column * WIDTH + 5, row * HEIGHT + 5);
            imageops::overlay(&mut sheet, &small, x.into(), y.into());
        }
        let to = Path::new(out).join(format!("panels-{}.png", n + 1));
        sheet.save(&to).map_err(|e| e.to_string())?;
        println!(
            "pages {}–{}: {}",
            part[0] + 1,
            part[part.len() - 1] + 1,
            to.display()
        );
    }
    times.sort_by(f64::total_cmp);
    if let (Some(middle), Some(most)) = (times.get(times.len() / 2), times.last()) {
        println!("finding them: p50 {middle:.1} ms, max {most:.1} ms");
    }
    Ok(())
}
