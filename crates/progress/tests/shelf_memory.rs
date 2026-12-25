//! What the analysis of a whole Library takes in memory. A phone ends an app
//! that takes too much, so this is worth measuring after a change to `Shelf`.
//!
//! `cargo test -p hanstat-progress --test shelf_memory -- --ignored --nocapture`
use hanstat_progress::history::shelf::{Edition, Places, Shelf};
use hanstat_reading_core::lang::Lang;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Counted;
static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        MOST.fetch_max(NOW.fetch_add(l.size(), Relaxed) + l.size(), Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static COUNTED: Counted = Counted;

const SECTIONS: u64 = 150;
struct Loaded {
    words: Vec<(String, u32)>,
    hits: Vec<Vec<(u32, u32)>>,
    sections: Vec<(u64, u64)>,
}
/// A long novel: about 12,000 different words and 400,000 running ones.
fn book(n: u64) -> Loaded {
    let mut seed = n * 977 + 7;
    let mut chance = move || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as f64 / (1u64 << 31) as f64
    };
    let (mut words, mut hits) = (vec![], vec![]);
    for i in 0..12_000u32 {
        // The first words are in every book, the others in some.
        let id = if i < 4000 {
            i
        } else {
            4000 + (chance() * 90_000.) as u32
        };
        let count = (45_000. / f64::from(i + 1)).ceil() as u32;
        let mut at = std::collections::BTreeMap::new();
        for _ in 0..count {
            *at.entry((chance() * SECTIONS as f64) as u32).or_insert(0) += 1
        }
        let c = |n: u32| char::from_u32(0x4e00 + n).unwrap();
        words.push((format!("{}{}", c(id % 6000), c(id / 6000 + id % 97)), count));
        hits.push(at.into_iter().collect())
    }
    Loaded {
        words,
        hits,
        sections: (0..SECTIONS).map(|s| (s * 2700, 2700)).collect(),
    }
}
fn add(s: &mut Shelf, n: u64, b: Loaded) {
    let info = Edition {
        id: format!("book{n}"),
        title: format!("Book {n}"),
        ..Default::default()
    };
    let places = Places {
        sections: &b.sections,
        hits: &b.hits,
    };
    s.add(info, Lang::Zh, true, false, &b.words, Some(places), |w| {
        (w.len() % 2 == 0, false)
    })
}
#[test]
#[ignore = "Measurement"]
fn shelf_memory() {
    let books = std::env::var("HANSTAT_BOOKS").map_or(100, |n| n.parse::<u64>().unwrap());
    let mb = |n: usize| n as f64 / 1_048_576.;
    let dir = std::env::temp_dir();
    for disk in [false, true] {
        let start = NOW.load(Relaxed);
        MOST.store(start, Relaxed);
        let time = std::time::Instant::now();
        let mut s = if disk {
            Shelf::in_folder(&dir)
        } else {
            Shelf::default()
        };
        for n in 0..books {
            add(&mut s, n, book(n))
        }
        println!(
            "{books} books, word lists {}: kept {:.0} MB, most {:.0} MB, {:.1} s",
            if disk { "on disk" } else { "in memory" },
            mb(NOW.load(Relaxed) - start),
            mb(MOST.load(Relaxed) - start),
            time.elapsed().as_secs_f64()
        );
    }
}
