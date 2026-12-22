//! The bundled Japanese frequency list: Jiten's ranks over novels (CC BY-SA 4.0,
//! `data/Jiten-LICENSE.txt`), keyed as the Japanese analysis keys its words.
use std::sync::LazyLock;

/// The Jiten list unpacked: its text, and where each data line starts. The
/// file is sorted by key, so the lines are binary-searched as they are
/// (about 7 MB in all, against twice that for a map of 310,000 keys).
struct Ranks {
    text: String,
    lines: Vec<u32>,
}

impl Ranks {
    fn load() -> Ranks {
        use std::io::Read;
        let mut text = String::new();
        if let Err(e) =
            flate2::read::GzDecoder::new(&include_bytes!("../../../data/Jiten-Novel.tsv.gz")[..])
                .read_to_string(&mut text)
        {
            eprintln!("Japanese frequency list: {e}");
            text.clear();
        }
        let mut lines = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            if !line.starts_with('#') && line.contains('\t') {
                lines.push(at as u32);
            }
            at += line.len();
        }
        let r = Ranks { text, lines };
        debug_assert!(r.lines.is_sorted_by(|&a, &b| r.row(a).1 <= r.row(b).1));
        r
    }

    /// (rank, key) of the line starting at `at`.
    fn row(&self, at: u32) -> (&str, &str) {
        let line = &self.text[at as usize..];
        let line = line.split('\n').next().unwrap_or_default();
        line.split_once('\t').unwrap_or_default()
    }
}

static RANKS: LazyLock<Ranks> = LazyLock::new(Ranks::load);

/// A word's rank in the Jiten Novel frequency list (1 = most frequent; CC
/// BY-SA 4.0, `data/Jiten-LICENSE.txt`), by analysis key. The whole list is
/// bundled, unpacked on first use.
pub fn frequency_rank(key: &str) -> Option<u32> {
    let r = &*RANKS;
    let i = r.lines.binary_search_by(|&at| r.row(at).1.cmp(key)).ok()?;
    r.row(r.lines[i]).0.parse().ok()
}

/// Every (rank, key). Spellings of one word share its rank.
pub fn all() -> impl Iterator<Item = (u32, &'static str)> {
    let r: &'static Ranks = &RANKS;
    r.lines
        .iter()
        .map(|&at| r.row(at))
        .filter_map(|(n, k)| Some((n.parse().ok()?, k)))
}
