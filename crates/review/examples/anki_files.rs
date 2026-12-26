//! Tries the reading and writing of Anki files. Prints numbers only, never
//! what is on a card.
//!
//! `anki_files import <folder> <file>...`, `anki_files export <folder> <file> [older]`.
//! `anki_files sample <folder>` makes up 50,000 cards, `anki_files undo <folder>`.
//! The folder holds `review.db` and is made if needed. A file is a package or
//! a copy of `collection.anki2`.

use hanstat_review::anki::{Stage, export, import, package::Package};
use hanstat_review::{Store, day::Today, media, sample, store::now_ms};
use std::path::Path;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [what, dir, files @ ..] = &args[..] else {
        return Err("import|export <folder> <file>...".into());
    };
    let dir = Path::new(dir);
    std::fs::create_dir_all(dir)?;
    let mut s = Store::open(&dir.join("review.db"))?;
    let (scratch, pictures) = (dir.join("scratch"), dir.join("media"));
    // Central European winter time, as the test collection.
    let offset = |_: i64| 60;
    let today = Today::new(now_ms(), 240, offset);
    let begun = Instant::now();
    let mut last: Option<(Stage, Instant)> = None;
    let mut watch = |stage: Stage, done: usize, all: usize| {
        if last.is_none_or(|l| l.0 != stage || l.1.elapsed().as_secs() >= 5) {
            println!("  {stage:?} {done}/{all} after {:.1?}", begun.elapsed());
            last = Some((stage, Instant::now()));
        }
        true
    };
    if what == "sample" {
        let size = sample::Size {
            media: 0,
            ..sample::FULL
        };
        sample::fill(&mut s, size, None, now_ms())?;
        return Ok(());
    }
    if what == "undo" {
        let start = Instant::now();
        println!("undone: {} in {:.2?}", s.undo()?.is_some(), start.elapsed());
        return Ok(());
    }
    if what == "export" {
        let options = export::Options {
            decks: None,
            cards: None,
            schedule: true,
            media: true,
            older: files.get(1).is_some_and(|o| o == "older"),
        };
        let start = Instant::now();
        let to = Path::new(&files[0]);
        let report = export::export(
            &mut s, to, &scratch, &pictures, &options, &today, &offset, &mut watch,
        )?;
        println!("{report:?} in {:.2?}", start.elapsed());
        return Ok(());
    }
    for file in files {
        let path = Path::new(file);
        println!("== {}", path.file_name().unwrap_or_default().display());
        let start = Instant::now();
        let package = file.ends_with("pkg");
        let mut p = if package {
            Package::open(path, &scratch)?
        } else {
            Package::collection(path, &path.with_extension("media"))?
        };
        println!("opened in {:.2?}", start.elapsed());
        let start = Instant::now();
        let look = import::look(&s, &p, &offset)?;
        for d in &look.decks {
            println!(
                "  deck of depth {}: {} cards, {:?}",
                d.path.len(),
                d.cards,
                d.lang
            );
        }
        for k in &look.kinds {
            println!("  note type: {} notes, {:?}", k.notes, k.known);
        }
        println!(
            "  {} notes ({} here), {} cards, {} reviews ({} alone), {} media files of {} KB, in {:.2?}",
            look.notes,
            look.notes_here,
            look.cards,
            look.reviews,
            look.reviews_alone,
            look.media,
            look.media_size / 1024,
            start.elapsed()
        );
        let start = Instant::now();
        let mut report =
            import::import(&mut s, &p, &Default::default(), &today, &offset, &mut watch)?;
        let conflicts = std::mem::take(&mut report.conflicts).len();
        let absent = std::mem::take(&mut report.absent).len();
        println!(
            "  {report:?}, {conflicts} conflicts, {absent} absent, in {:.2?}",
            start.elapsed()
        );
        let start = Instant::now();
        let mut done = import::media(&mut s, &mut p, &pictures, &offset, &mut watch)?;
        let missing = std::mem::take(&mut done.missing).len();
        println!("  {done:?}, {missing} missing, in {:.2?}", start.elapsed());
    }
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        println!(
            "{}",
            status
                .lines()
                .find(|l| l.starts_with("VmHWM"))
                .unwrap_or("")
        );
    }
    let count = |what: &str| s.query_row(what, [], |r| r.get::<_, u32>(0));
    println!(
        "here: {} decks, {} notes, {} cards ({} new), {} reviews, media {:?}",
        count("SELECT count(*) FROM decks")?,
        count("SELECT count(*) FROM notes")?,
        count("SELECT count(*) FROM cards")?,
        count("SELECT count(*) FROM cards WHERE due_day IS NULL")?,
        count("SELECT count(*) FROM reviews")?,
        media::total(&s)?
    );
    Ok(())
}
