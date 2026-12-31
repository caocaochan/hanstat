//! Measures [`hanstat_reading_core::realign`] on a real book:
//! `realign <old file> <new file>`, or one file against a damaged copy of itself.
use hanstat_reading_core::{epub::Epub, realign::Realign};
use std::{path::Path, time::Instant};

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    let open =
        |p: &String| Epub::open_bounded(Path::new(p), Default::default(), Default::default());
    let (old, new) = (
        open(&files[0]).unwrap(),
        open(files.last().unwrap()).unwrap(),
    );
    let t = Instant::now();
    let r = Realign::of(&old, &new);
    println!(
        "{:?}, chapters {:?}, {:.2}% shared",
        t.elapsed(),
        r.chapters(),
        r.shared * 100.
    );
    let n = old.spine.len() as u32;
    let t = Instant::now();
    for i in 0..=10 {
        let spine = (n - 1) * i / 10;
        println!("{spine:5} + 500 -> {:?}", r.place(spine, 500))
    }
    println!("11 places in {:?}", t.elapsed());
}
