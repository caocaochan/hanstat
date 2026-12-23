//! Times what the comic reader does with a file (docs/comics-plan.md §9):
//! `cargo run --release -p hanstat-comics --example comics_bench -- comic.cbz [width]`
//! `width` is how wide a page is on the screen, in pixels.

use hanstat_comics::book::{Book, Input};
use hanstat_comics::{picture, reading};
use std::path::Path;
use std::time::Instant;

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn show(what: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let at = |p: f64| times[((times.len() - 1) as f64 * p) as usize];
    println!(
        "{what:24} p50 {:7.1} ms   p95 {:7.1} ms   max {:7.1} ms",
        at(0.5),
        at(0.95),
        at(1.0)
    );
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("comics_bench <comic> [width]")?;
    let width: u32 = args.next().and_then(|w| w.parse().ok()).unwrap_or(1000);
    let cache = std::env::temp_dir().join("comics-bench");

    let mut opened = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let mut book = Book::open(Input::at(Path::new(&path))?, &cache, &mut |_, _| true)?;
        // As the reader does, for the language and the words.
        book.text_inside();
        let image = picture::decode(&book.page(0)?)?;
        picture::bgra_tiles(&image, width.min(image.width()), 1024, false);
        opened.push(ms(start));
    }
    println!("{:.0} ms with a cold file cache", opened[0]);
    show("open to first page", opened);

    let mut book = Book::open(Input::at(Path::new(&path))?, &cache, &mut |_, _| true)?;
    // Spread over the whole comic, in about ten seconds.
    let step = (book.len() / 60).max(1);
    let (mut read, mut decode, mut fast, mut sharp, mut hash) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for page in (0..book.len()).step_by(step) {
        let t = Instant::now();
        let bytes = book.page(page)?;
        read.push(ms(t));
        let t = Instant::now();
        reading::picture_hash(&bytes);
        hash.push(ms(t));
        let t = Instant::now();
        let image = picture::decode(&bytes)?;
        decode.push(ms(t));
        for (sharpen, times) in [(false, &mut fast), (true, &mut sharp)] {
            let t = Instant::now();
            picture::bgra_tiles(&image, width.min(image.width()), 1024, sharpen);
            times.push(ms(t));
        }
    }
    println!(
        "{} of {} pages, {width} pixels wide",
        read.len(),
        book.len()
    );
    show("read a page", read);
    show("hash", hash);
    show("decode", decode);
    show("tiles, quick", fast);
    show("tiles, sharp", sharp);
    Ok(())
}
