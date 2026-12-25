//! Where the word lists of the books are kept.
//!
//! A long novel has over ten thousand different words. A Library can have
//! thousands of books, and hardly any page looks at more than one of them
//! closely. So a list is packed into a temporary file as soon as its book is
//! counted, and read back when a page asks for it. The file has no name that
//! outlives the app. Without a folder for it the packed lists stay in memory.
use super::*;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};

/// Every spelling of the Library once, by number.
#[derive(Default)]
pub(super) struct Spellings {
    ids: HashMap<Arc<str>, u32>,
    list: Vec<Arc<str>>,
}
impl Spellings {
    pub fn add(&mut self, s: &str) -> u32 {
        if let Some(id) = self.ids.get(s) {
            return *id;
        }
        let id = self.list.len() as u32;
        let s = Arc::<str>::from(s);
        self.list.push(s.clone());
        self.ids.insert(s, id);
        id
    }
    pub fn find(&self, s: &str) -> Option<u32> {
        self.ids.get(s).copied()
    }
    pub fn len(&self) -> usize {
        self.list.len()
    }
}
impl std::ops::Index<u32> for Spellings {
    type Output = Arc<str>;
    fn index(&self, id: u32) -> &Arc<str> {
        &self.list[id as usize]
    }
}

/// One word of one book, by the numbers of its spellings.
#[derive(Clone, Copy)]
pub(super) struct Packed {
    pub word: u32,
    pub shown: u32,
    pub count: u64,
    pub opening: u64,
    pub first: Option<u32>,
    pub known: bool,
    pub name: bool,
}
const KNOWN: u8 = 1;
const NAME: u8 = 2;
const SHOWN: u8 = 4;
const FIRST: u8 = 8;
const START: u8 = 16;
fn put(out: &mut Vec<u8>, mut n: u64) {
    while n > 127 {
        out.push(n as u8 | 128);
        n >>= 7
    }
    out.push(n as u8)
}
fn take(from: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let (b, rest) = from.split_first()?;
        *from = rest;
        n |= u64::from(b & 127) << shift;
        if b & 128 == 0 {
            return Some(n);
        }
    }
    None
}
impl Packed {
    pub fn write(&self, out: &mut Vec<u8>) {
        let flag = |on: bool, f: u8| if on { f } else { 0 };
        out.push(
            flag(self.known, KNOWN)
                | flag(self.name, NAME)
                | flag(self.shown != self.word, SHOWN)
                | flag(self.first.is_some(), FIRST)
                | flag(self.opening > 0, START),
        );
        put(out, self.word.into());
        put(out, self.count);
        if self.shown != self.word {
            put(out, self.shown.into())
        }
        if let Some(n) = self.first {
            put(out, n.into())
        }
        if self.opening > 0 {
            put(out, self.opening)
        }
    }
    fn read(from: &mut &[u8]) -> Option<Self> {
        let (&flags, rest) = from.split_first()?;
        *from = rest;
        let word = take(from)? as u32;
        let count = take(from)?;
        let has = |f: u8| flags & f != 0;
        Some(Self {
            word,
            count,
            shown: if has(SHOWN) { take(from)? as u32 } else { word },
            first: if has(FIRST) {
                Some(take(from)? as u32)
            } else {
                None
            },
            opening: if has(START) { take(from)? } else { 0 },
            known: has(KNOWN),
            name: has(NAME),
        })
    }
}

/// Where the list of one book is.
#[derive(Debug)]
pub(super) enum Place {
    Memory(Box<[u8]>),
    File { at: u64, len: usize },
}
impl Default for Place {
    fn default() -> Self {
        Self::Memory(Box::default())
    }
}
#[derive(Default)]
pub(super) struct Lists {
    file: Option<Mutex<std::fs::File>>,
    end: u64,
}
impl Lists {
    pub fn in_folder(dir: &std::path::Path) -> Self {
        Self {
            file: tempfile::tempfile_in(dir).ok().map(Mutex::new),
            end: 0,
        }
    }
    pub fn keep(&mut self, list: Vec<u8>) -> Place {
        let at = self.end;
        let written = self.file.as_mut().and_then(|f| {
            let f = f.get_mut().ok()?;
            f.seek(SeekFrom::Start(at)).ok()?;
            f.write_all(&list).ok()
        });
        // A full disk is no reason to have no analysis.
        if written.is_none() {
            return Place::Memory(list.into());
        }
        self.end += list.len() as u64;
        Place::File {
            at,
            len: list.len(),
        }
    }
    /// Every word of one book, in the order of the words.
    pub fn each(&self, p: &Place, mut f: impl FnMut(Packed)) -> Result<()> {
        let mut own = vec![];
        let mut from = match p {
            Place::Memory(b) => &b[..],
            Place::File { at, len } => {
                own.resize(*len, 0);
                let file = self.file.as_ref().ok_or("The word lists are gone")?;
                let mut file = file.lock().map_err(|_| "The word lists are gone")?;
                file.seek(SeekFrom::Start(*at))?;
                file.read_exact(&mut own)?;
                &own[..]
            }
        };
        while !from.is_empty() {
            f(Packed::read(&mut from).ok_or("A word list is damaged")?)
        }
        Ok(())
    }
}

/// The words a page looks for in many books.
pub(in super::super) struct Wanted(Vec<u32>, usize);
impl Wanted {
    pub(super) fn new<'a>(s: &Spellings, words: impl IntoIterator<Item = &'a str>) -> Self {
        let mut at = vec![];
        let mut some = 0;
        for (i, w) in words.into_iter().enumerate() {
            if let Some(id) = s.find(w) {
                at.resize(at.len().max(id as usize + 1), u32::MAX);
                at[id as usize] = i as u32;
                some += 1
            }
        }
        Self(at, some)
    }
    pub(super) fn none(&self) -> bool {
        self.1 == 0
    }
    pub(super) fn at(&self, word: u32) -> Option<usize> {
        self.0
            .get(word as usize)
            .filter(|i| **i != u32::MAX)
            .map(|i| *i as usize)
    }
}

/// One book day by day. What it is measured against hardly ever changes, so
/// that part is written only when it does.
#[derive(Default, Debug, Clone)]
pub(in super::super) struct Days {
    /// Day, known words, and known words of the opening.
    known: Vec<(i32, u32, u32)>,
    /// Day, all words, and all words of the opening.
    all: Vec<(i32, u32, u32)>,
}
impl Days {
    /// Days come in order.
    pub(super) fn push(&mut self, day: i32, c: Counts) {
        let set = |v: &mut Vec<(i32, u32, u32)>, a: u64, b: u64, always: bool| {
            let now = (day, a as u32, b as u32);
            match v.last_mut() {
                Some(l) if l.0 == day => *l = now,
                Some(l) if !always && (l.1, l.2) == (now.1, now.2) => {}
                _ => v.push(now),
            }
        };
        set(&mut self.known, c.known, c.start, true);
        set(&mut self.all, c.total, c.opening, false)
    }
    fn counts(&self, k: (i32, u32, u32)) -> Counts {
        let n = self.all.partition_point(|a| a.0 <= k.0);
        let a = n.checked_sub(1).map_or((0, 0, 0), |n| self.all[n]);
        Counts {
            total: a.1.into(),
            known: k.1.into(),
            opening: a.2.into(),
            start: k.2.into(),
        }
    }
    /// The last change up to this day.
    pub(super) fn at(&self, day: i32) -> Option<Counts> {
        let n = self.known.partition_point(|k| k.0 <= day);
        Some(self.counts(self.known[n.checked_sub(1)?]))
    }
    pub(super) fn between(&self, from: i32, to: i32) -> impl Iterator<Item = (i32, Counts)> {
        self.known
            .iter()
            .filter(move |k| (from..=to).contains(&k.0))
            .map(|k| (k.0, self.counts(*k)))
    }
}
#[test]
fn progress_shelf_lists_come_back_as_written() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let book = |n: u32| {
        (0..500)
            .map(|i| Packed {
                word: i * n * 97,
                shown: i * n * 97 + u32::from(i % 7 == 0),
                count: u64::from(i) * 1_000_003,
                opening: u64::from(i % 3) * 20_000_000,
                first: (i % 2 == 0).then_some(i),
                known: i % 5 == 0,
                name: i % 11 == 0,
            })
            .collect::<Vec<_>>()
    };
    let same = |a: &Packed, b: &Packed| {
        let all = |p: &Packed| {
            (
                p.word, p.shown, p.count, p.opening, p.first, p.known, p.name,
            )
        };
        assert_eq!(all(a), all(b))
    };
    for mut lists in [
        Lists::default(),
        Lists::in_folder(dir.path()),
        Lists::in_folder(&dir.path().join("missing")),
    ] {
        let places = [1, 2, 3].map(|n| {
            let mut out = vec![];
            book(n).iter().for_each(|p| p.write(&mut out));
            lists.keep(out)
        });
        for n in [3, 1, 2] {
            let mut got = vec![];
            lists.each(&places[n as usize - 1], |p| got.push(p))?;
            let want = book(n);
            assert_eq!(got.len(), want.len());
            want.iter().zip(&got).for_each(|(a, b)| same(a, b))
        }
    }
    Ok(())
}
