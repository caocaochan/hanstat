//! Words marked on the pages by what the user knows: the unknown ones, or
//! every word by its status in Anki, underlined or on a coloured background.
//!
//! Nothing is segmented or measured while a frame is drawn. A background
//! thread (started the first time marks are on) cuts the text around the
//! page shown into words, a block of about [`BLOCK`] characters at a time,
//! with the segmenter the book was analysed with and its rare-token clean-up,
//! so a word here is the word the Library counts. Blocks hold words, not
//! statuses: a change of the known words segments nothing again. Each page's
//! marks are tessellated once into a mesh, kept until what it shows changes;
//! drawing it again is adding one shared mesh.

use super::layout::ChapterLayout;
use super::theme::Theme;
use super::tree::Chapter;
use eframe::egui::{self, Rect, Vec2, epaint};
use hanstat::anki::{self, Knowledge, Status};
use hanstat::chars::{self, Class};
use hanstat::lexicon;
use hanstat::profile::Profile;
use hanstat::script::{self, Variant};
use hanstat::segment::{Segmenter, SegmenterKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Characters in a block, about two or three pages: the most the thread
/// works through before it looks again at where the reader is.
const BLOCK: usize = 1500;
/// Blocks made ahead of the page shown, across the chapter's end.
const AHEAD: usize = 2;
/// Blocks kept.
const KEEP: usize = 64;
/// Longest word, in segmenter tokens and in characters, looked for among
/// the user's words where the segmenter splits it (想/到: 想到).
const JOIN_TOKENS: usize = 4;
const JOIN_CHARS: u32 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Mode {
    #[default]
    Off,
    Unknown,
    Anki,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum MarkStyle {
    #[default]
    Underline,
    Background,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct MarkSettings {
    pub(super) mode: Mode,
    pub(super) style: MarkStyle,
    /// The statuses marked in [`Mode::Anki`], as [`STATUSES`].
    pub(super) statuses: [bool; 5],
}

impl Default for MarkSettings {
    fn default() -> Self {
        MarkSettings {
            mode: Mode::Off,
            style: MarkStyle::Underline,
            statuses: [true, true, true, true, false],
        }
    }
}

/// In the order of [`Theme::words`].
pub(super) const STATUSES: [Status; 5] = [
    Status::NotInAnki,
    Status::New,
    Status::Learning,
    Status::Young,
    Status::Mature,
];

fn index(s: Status) -> Option<usize> {
    STATUSES.iter().position(|x| *x == s)
}

/// What the app knows of the open book, asked for once.
#[derive(Clone, Default)]
pub struct Setup {
    pub korean: bool,
    /// The book's word data ([`Profile`]).
    pub profile: PathBuf,
    /// The user dictionary, and the word lists given to the segmenter.
    pub user_words: Vec<String>,
    pub known_words: Vec<String>,
}

/// A token of the text: characters `start..end` of [`Chapter::chars`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct Token {
    start: u32,
    end: u32,
    /// Index in [`Block::words`].
    word: u32,
}

/// A stretch of a chapter cut into words (those with Chinese characters).
struct Block {
    range: Range<u32>,
    tokens: Vec<Token>,
    /// Each distinct word, and whether it is or contains a name.
    words: Vec<(Box<str>, bool)>,
}

/// A [`Words::word_around`] asked: spine, character, blocks seq and
/// generation then.
type WordAsked = (usize, u32, u64, u64);

/// The book's word around a character, as [`Words::word_here`] finds it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct WordHere {
    pub lemma: Option<String>,
    /// Its characters.
    pub range: Range<u32>,
    /// Where the words end from the character asked on (the word's own end
    /// first), up to [`hanstat::dict::split::SCAN`] characters on: in
    /// characters from it.
    pub ends: Vec<usize>,
}

/// The page shown: the chapter and the range of its characters.
#[derive(Clone, Debug, PartialEq)]
struct Want {
    spine: usize,
    range: Range<u32>,
    /// Chapters built: one missing before may be there now.
    built: usize,
}

#[derive(Default)]
struct State {
    want: Option<Want>,
    stop: bool,
    blocks: BTreeMap<(usize, u32), Arc<Block>>,
    error: Option<String>,
    /// The segmenter the thread cuts with, once loaded.
    kind: Option<SegmenterKind>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    /// Bumped with every block: a page drawn incomplete is made again.
    seq: AtomicU64,
}

type Chapters = Arc<Mutex<Vec<Option<Arc<Chapter>>>>>;

/// One page's marks, ready to draw.
struct PageMesh {
    layout: Arc<ChapterLayout>,
    page: usize,
    off: Vec2,
    ppp: f32,
    theme_words: [egui::Color32; 5],
    theme_dark: bool,
    generation: u64,
    /// Made with every block it needs; else made again as blocks arrive.
    complete: bool,
    seq: u64,
    used: u64,
    mesh: Option<Arc<epaint::Mesh>>,
}

pub(super) struct Words {
    shared: Arc<Shared>,
    chapters: Chapters,
    built: Arc<AtomicUsize>,
    traditional: bool,
    ctx: egui::Context,
    started: bool,
    setup: Option<Setup>,
    settings: MarkSettings,
    /// Anki and the word lists together; Anki alone.
    known: Option<Arc<Knowledge>>,
    anki: Option<Arc<Knowledge>>,
    /// Anki is still being read: nothing is marked yet.
    pending: bool,
    /// Words added to Anki from the popup since the collection was read.
    added: HashSet<String>,
    /// Bumped when what the marks show changes.
    generation: u64,
    asked: Option<Want>,
    pages: Vec<PageMesh>,
    frame: u64,
    /// Cut with LTP where the book was cut with CKIP (the popup's words:
    /// CKIP is too slow to cut while the reader points).
    no_ckip: bool,
    korean: bool,
    /// The last [`Words::word_around`] asked, and its answer.
    last_word: std::cell::Cell<Option<(WordAsked, Option<WordHere>)>>,
    #[cfg(test)]
    pub(super) built_meshes: usize,
}

impl Drop for Words {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().stop = true;
        self.shared.wake.notify_all();
    }
}

impl Words {
    pub(super) fn new(
        chapters: Chapters,
        built: Arc<AtomicUsize>,
        traditional: bool,
        ctx: &egui::Context,
    ) -> Words {
        Words {
            shared: Arc::default(),
            chapters,
            built,
            traditional,
            ctx: ctx.clone(),
            started: false,
            setup: None,
            settings: MarkSettings::default(),
            known: None,
            anki: None,
            pending: false,
            added: HashSet::new(),
            generation: 0,
            asked: None,
            pages: Vec::new(),
            frame: 0,
            no_ckip: false,
            korean: false,
            last_word: std::cell::Cell::new(None),
            #[cfg(test)]
            built_meshes: 0,
        }
    }

    /// Words for the popup: never cut with CKIP (LTP instead).
    pub(super) fn without_ckip(mut self) -> Words {
        self.no_ckip = true;
        self
    }

    pub(super) fn korean(mut self, korean: bool) -> Words {
        self.korean = korean;
        self
    }

    /// The app hasn't said yet how to segment the book.
    pub(super) fn needs_setup(&self) -> bool {
        self.setup.is_none()
    }

    /// Start cutting words (once the app has said how), marks or not: for
    /// the popup. `true` once the thread runs.
    pub(super) fn run(&mut self) -> bool {
        self.start();
        self.started
    }

    fn start(&mut self) {
        if self.started {
            return;
        }
        let Some(setup) = self.setup.clone() else {
            return;
        };
        self.started = true;
        let (shared, chapters, trad, ctx, no_ckip) = (
            self.shared.clone(),
            self.chapters.clone(),
            self.traditional,
            self.ctx.clone(),
            self.no_ckip,
        );
        let spawned = std::thread::Builder::new()
            .name("reader-words".into())
            .spawn(move || work(&shared, &chapters, &setup, trad, no_ckip, &ctx));
        if let Err(e) = spawned {
            self.shared.state.lock().unwrap().error = Some(e.to_string());
        }
    }

    /// The word of the book at character `src` of chapter `spine`, as the
    /// marks cut it (the user's words the segmenter split joined): its
    /// characters. `None` off a word, or until its block is cut.
    #[cfg(test)]
    pub(super) fn word_around(&self, spine: usize, src: u32) -> Option<Range<u32>> {
        self.word_here(spine, src).map(|w| w.range)
    }

    /// [`Words::word_around`], with where the words after it end.
    pub(super) fn word_here(&self, spine: usize, src: u32) -> Option<WordHere> {
        let key = (
            spine,
            src,
            self.shared.seq.load(Ordering::Acquire),
            self.generation,
        );
        if let Some((k, r)) = self.last_word.take()
            && k == key
        {
            self.last_word.set(Some((k, r.clone())));
            return r;
        }
        let r = self.find_word(spine, src);
        self.last_word.set(Some((key, r.clone())));
        r
    }

    fn find_word(&self, spine: usize, src: u32) -> Option<WordHere> {
        let b = {
            let st = self.shared.state.lock().unwrap();
            st.blocks
                .range((spine, 0)..=(spine, src))
                .next_back()
                .map(|(_, b)| b.clone())?
        };
        if !b.range.contains(&src) {
            return None;
        }
        let scan = hanstat::dict::split::SCAN as u32;
        let mut joined = String::new();
        let mut found: Option<WordHere> = None;
        let mut i = 0;
        while let Some(t) = b.tokens.get(i) {
            let (n, _) = self.word_at(&b, i, &mut joined);
            let end = b.tokens[i + n - 1].end;
            match &mut found {
                None if t.start > src => return None,
                None if src < end => {
                    found = Some(WordHere {
                        range: t.start..end,
                        ends: vec![(end - src) as usize],
                        lemma: self.korean.then(|| b.words[t.word as usize].0.to_string()),
                    });
                }
                None => {}
                Some(_) if end - src > scan => break,
                Some(w) => w.ends.push((end - src) as usize),
            }
            i += n;
        }
        found
    }

    /// Marks are on, and the app hasn't said yet how to segment the book.
    pub(super) fn wants_setup(&self, mode: Mode) -> bool {
        mode != Mode::Off && self.setup.is_none()
    }

    pub(super) fn set_setup(&mut self, s: Setup) {
        self.setup = Some(s);
    }

    /// The user's forced words changed: once running, the thread stops and
    /// a new one cuts the text again with them (and the profile as it is now).
    pub(super) fn set_user_words(&mut self, words: &[String]) {
        let Some(setup) = &mut self.setup else { return };
        if setup.user_words == words {
            return;
        }
        setup.user_words = words.to_vec();
        if !self.started {
            return;
        }
        self.shared.state.lock().unwrap().stop = true;
        self.shared.wake.notify_all();
        self.shared = Arc::default();
        self.started = false;
        self.asked = None;
        self.last_word.set(None);
        self.generation += 1;
        self.start();
    }

    /// The app's known words, each frame.
    pub(super) fn set_known(&mut self, known: Option<&Arc<Knowledge>>) {
        if !same(self.known.as_ref(), known) {
            self.known = known.cloned();
            self.generation += 1;
        }
    }

    /// The words in Anki alone (`None`: Anki statistics are off), each frame.
    pub(super) fn set_anki(&mut self, anki: Option<&Arc<Knowledge>>, pending: bool) {
        if !same(self.anki.as_ref(), anki) {
            self.anki = anki.cloned();
            // The collection was read again: it says now.
            self.added.clear();
            self.generation += 1;
        }
        if self.pending != pending {
            self.pending = pending;
            self.generation += 1;
        }
    }

    /// `n` pages are drawn with all their marks (tests).
    #[cfg(test)]
    pub(super) fn drawn(&self, n: usize) -> bool {
        let now = self.pages.iter().filter(|p| p.used == self.frame);
        self.frame > 0 && now.clone().count() == n && now.clone().all(|p| p.complete)
    }

    pub(super) fn has_anki(&self) -> bool {
        self.anki.is_some()
    }

    pub(super) fn has_known(&self) -> bool {
        self.known.is_some()
    }

    pub(super) fn pending(&self) -> bool {
        self.pending
    }

    /// A note for `word` was added to Anki.
    pub(super) fn add_new(&mut self, word: &str) {
        let fold = self.anki.as_ref().is_none_or(|k| k.fold);
        if self.added.insert(anki::fold(word, fold)) {
            self.generation += 1;
        }
    }

    /// The segmenter the thread cuts with, once loaded (tests).
    #[cfg(test)]
    pub(super) fn segmenter(&self) -> Option<SegmenterKind> {
        self.shared.state.lock().unwrap().kind
    }

    /// Why words can't be marked, if so.
    pub(super) fn error(&self) -> Option<String> {
        if !self.started {
            return None;
        }
        self.shared.state.lock().unwrap().error.clone()
    }

    /// A new frame, with these settings; `false` if nothing is to be marked.
    pub(super) fn frame(&mut self, s: &MarkSettings) -> bool {
        if self.settings != *s {
            self.settings = s.clone();
            self.generation += 1;
        }
        let on = !self.pending
            && match s.mode {
                Mode::Off => false,
                Mode::Unknown => self.known.is_some(),
                Mode::Anki => self.anki.is_some(),
            };
        if !on {
            self.pages.clear();
            if self.asked.take().is_some() {
                self.shared.state.lock().unwrap().want = None;
            }
            return false;
        }
        self.start();
        self.frame += 1;
        true
    }

    /// The pages shown are these characters of chapter `spine`.
    pub(super) fn want(&mut self, spine: usize, range: Range<u32>) {
        let w = Want {
            spine,
            range,
            built: self.built.load(Ordering::Acquire),
        };
        if self.asked.as_ref() != Some(&w) {
            self.shared.state.lock().unwrap().want = Some(w.clone());
            self.shared.wake.notify_all();
            self.asked = Some(w);
        }
    }

    /// The marks on `page` of chapter `spine`, drawn at `off`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn page(
        &mut self,
        th: &Theme,
        l: &Arc<ChapterLayout>,
        ch: &Chapter,
        spine: usize,
        page: usize,
        off: Vec2,
        ppp: f32,
    ) -> Option<Arc<epaint::Mesh>> {
        let seq = self.shared.seq.load(Ordering::Acquire);
        let frame = self.frame;
        if let Some(p) = self
            .pages
            .iter_mut()
            .find(|p| p.page == page && Arc::ptr_eq(&p.layout, l))
            && p.ppp == ppp
            && p.theme_words == th.words
            && p.theme_dark == th.dark
            && p.generation == self.generation
            && (p.complete || p.seq == seq)
        {
            p.used = frame;
            if p.off != off {
                let delta = off - p.off;
                if let Some(mesh) = p.mesh.as_mut() {
                    Arc::make_mut(mesh).translate(delta);
                }
                p.off = off;
            }
            return p.mesh.clone();
        }
        let range = l.page_src(page);
        let (blocks, complete) = {
            let st = self.shared.state.lock().unwrap();
            blocks_over(&st.blocks, spine, &range)
        };
        let spans = self.spans(&blocks, &range, &ch.spoiler_ranges);
        let mesh = (!spans.is_empty())
            .then(|| Arc::new(self.mesh(th, l, page, off, ppp, &spans)))
            .filter(|m| !m.is_empty());
        #[cfg(test)]
        {
            self.built_meshes += 1;
        }
        // The pages of the frame before stay while the new ones are made.
        self.pages
            .retain(|p| p.used + 1 >= frame && !(p.page == page && Arc::ptr_eq(&p.layout, l)));
        self.pages.push(PageMesh {
            layout: l.clone(),
            page,
            off,
            ppp,
            theme_words: th.words,
            theme_dark: th.dark,
            generation: self.generation,
            complete,
            seq,
            used: frame,
            mesh: mesh.clone(),
        });
        mesh
    }

    /// The words of `range` to mark, in order, each with its colour.
    fn spans(
        &self,
        blocks: &[Arc<Block>],
        range: &Range<u32>,
        skip: &[Range<u32>],
    ) -> Vec<(Range<u32>, usize)> {
        let mut out = Vec::new();
        let mut joined = String::new();
        for b in blocks {
            // From the first word that reaches into the page.
            let mut i = b.tokens.partition_point(|t| t.end <= range.start);
            while let Some(t) = b.tokens.get(i) {
                if t.start >= range.end {
                    break;
                }
                let (n, mark) = self.word_at(b, i, &mut joined);
                let r = t.start..b.tokens[i + n - 1].end;
                i += n;
                if let Some(c) = mark
                    && !skip.iter().any(|s| r.start < s.end && s.start < r.end)
                {
                    out.push((r, c));
                }
            }
        }
        out
    }

    /// The word from token `i`: how many tokens it takes, and its colour.
    fn word_at(&self, b: &Block, i: usize, joined: &mut String) -> (usize, Option<usize>) {
        let first = b.tokens[i];
        let word = |t: &Token| &b.words[t.word as usize];
        if self.korean {
            let (lemma, name) = word(&first);
            return (1, self.mark(lemma, *name));
        }
        // The longest word of the user's own the segmenter split here.
        let mut n = 1;
        let mut end = first.end;
        joined.clear();
        joined.push_str(&word(&first).0);
        let mut longest = None;
        while n < JOIN_TOKENS
            && let Some(t) = b.tokens.get(i + n)
            && t.start == end
            && t.end - first.start <= JOIN_CHARS
        {
            joined.push_str(&word(t).0);
            end = t.end;
            n += 1;
            if self.listed(joined) {
                longest = Some((n, self.mark(joined, false)));
            }
        }
        longest.unwrap_or_else(|| {
            let (w, name) = word(&first);
            (1, self.mark(w, *name))
        })
    }

    /// `w` is a word of the user's: in Anki or a list.
    fn listed(&self, w: &str) -> bool {
        self.known
            .as_ref()
            .is_some_and(|k| k.word(w) != Status::NotInAnki)
            || self
                .anki
                .as_ref()
                .is_some_and(|k| k.word(w) != Status::NotInAnki)
            || self.added_now(w)
    }

    fn added_now(&self, w: &str) -> bool {
        !self.added.is_empty() && {
            let fold = self.anki.as_ref().is_none_or(|k| k.fold);
            self.added.contains(&anki::fold(w, fold))
        }
    }

    /// The colour `w` is marked in, if it is. Names are left alone unless
    /// the user has them in Anki.
    fn mark(&self, w: &str, name: bool) -> Option<usize> {
        let known = self.known.as_ref().map_or(Status::NotInAnki, |k| k.word(w));
        match self.settings.mode {
            Mode::Off => None,
            Mode::Unknown => (!known.is_known() && !name).then_some(0),
            Mode::Anki => {
                let mut s = self.anki.as_ref().map_or(Status::NotInAnki, |k| k.word(w));
                if s == Status::NotInAnki && self.added_now(w) {
                    s = Status::New;
                }
                // Known without Anki: not one to learn.
                if s == Status::NotInAnki && (name || known.is_known()) {
                    return None;
                }
                index(s).filter(|i| self.settings.statuses[*i])
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn mesh(
        &self,
        th: &Theme,
        l: &ChapterLayout,
        page: usize,
        off: Vec2,
        ppp: f32,
        spans: &[(Range<u32>, usize)],
    ) -> epaint::Mesh {
        let mut tess = epaint::Tessellator::new(
            ppp,
            epaint::TessellationOptions::default(),
            [1, 1],
            Vec::new(),
        );
        let mut mesh = epaint::Mesh::default();
        l.span_boxes(page, spans, |c, b| {
            // Between two marked words side by side; around the characters.
            let (gap, pad) = (b.em * 0.05, b.em * 0.1);
            let r = along(b.rect.translate(off), l.vertical, gap);
            let shape = match self.settings.style {
                MarkStyle::Background => {
                    let across = if l.vertical {
                        egui::vec2(pad, 0.0)
                    } else {
                        egui::vec2(0.0, pad)
                    };
                    epaint::RectShape::filled(r.expand2(across), 3.0, th.word_fill(c))
                }
                MarkStyle::Underline => {
                    let thick = ((b.em * 0.09).max(1.5) * ppp).round().max(1.0) / ppp;
                    // Under the line; left of a column, as a side line is.
                    let line = if l.vertical {
                        Rect::from_min_max(
                            egui::pos2(r.left() - pad * 0.5 - thick, r.top()),
                            egui::pos2(r.left() - pad * 0.5, r.bottom()),
                        )
                    } else {
                        Rect::from_min_max(
                            egui::pos2(r.left(), r.bottom() + pad * 0.5),
                            egui::pos2(r.right(), r.bottom() + pad * 0.5 + thick),
                        )
                    };
                    epaint::RectShape::filled(line, 0.0, th.word_line(c))
                }
            };
            tess.tessellate_rect(&shape, &mut mesh);
        });
        mesh
    }
}

/// `r` shortened by `d` at both ends of its line.
fn along(r: Rect, vertical: bool, d: f32) -> Rect {
    if vertical {
        r.shrink2(egui::vec2(0.0, d))
    } else {
        r.shrink2(egui::vec2(d, 0.0))
    }
}

fn same(a: Option<&Arc<Knowledge>>, b: Option<&Arc<Knowledge>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// The blocks there are over `range` of chapter `spine`, and whether they
/// cover it.
fn blocks_over(
    blocks: &BTreeMap<(usize, u32), Arc<Block>>,
    spine: usize,
    range: &Range<u32>,
) -> (Vec<Arc<Block>>, bool) {
    let first = blocks
        .range((spine, 0)..=(spine, range.start))
        .next_back()
        .map_or(range.start, |(k, _)| k.1);
    let v: Vec<Arc<Block>> = blocks
        .range((spine, first)..(spine, range.end.max(first)))
        .map(|(_, b)| b.clone())
        .filter(|b| b.range.end > range.start)
        .collect();
    let mut at = range.start;
    for b in &v {
        if b.range.start > at {
            return (v, false);
        }
        at = b.range.end;
    }
    let all = at >= range.end;
    (v, all)
}

/// Where chapter text is cut into blocks: at paragraph ends (a word never
/// crosses one), [`BLOCK`] characters or more apart. The last block takes
/// the rest.
fn cuts(chars: &[char]) -> Vec<Range<u32>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in chars.iter().enumerate() {
        if *c == '\0' && i + 1 - start >= BLOCK {
            out.push(start as u32..i as u32 + 1);
            start = i + 1;
        }
    }
    if start < chars.len() {
        out.push(start as u32..chars.len() as u32);
    }
    out
}

/// The thread: cuts what is wanted, sleeps when all of it is there.
fn work(
    shared: &Shared,
    chapters: &Chapters,
    setup: &Setup,
    traditional: bool,
    no_ckip: bool,
    ctx: &egui::Context,
) {
    let mut engine: Option<Engine> = None;
    let mut ranges: HashMap<usize, Arc<Vec<Range<u32>>>> = HashMap::new();
    let chapter = |i: usize| chapters.lock().unwrap().get(i).cloned().flatten();
    let mut done: Option<Want> = None;
    loop {
        let want = {
            let mut st = shared.state.lock().unwrap();
            loop {
                if st.stop {
                    return;
                }
                match &st.want {
                    Some(w) if done.as_ref() != Some(w) => break w.clone(),
                    _ => st = shared.wake.wait(st).unwrap(),
                }
            }
        };
        ranges.retain(|s, _| s.abs_diff(want.spine) <= 2);
        let mut cut = |s: usize| -> Option<Arc<Vec<Range<u32>>>> {
            if let Some(r) = ranges.get(&s) {
                return Some(r.clone());
            }
            let r = Arc::new(cuts(&chapter(s)?.chars));
            ranges.insert(s, r.clone());
            Some(r)
        };
        let jobs = jobs(&want, &mut cut);
        let next = {
            let mut st = shared.state.lock().unwrap();
            if st.blocks.len() > KEEP {
                let spine = want.spine;
                st.blocks.retain(|(s, a), _| {
                    jobs.iter().any(|(x, r)| x == s && r.start == *a)
                        || (*s == spine && a.abs_diff(want.range.start) < 24 * BLOCK as u32)
                });
            }
            jobs.into_iter()
                .find(|(s, r)| !st.blocks.contains_key(&(*s, r.start)))
        };
        let Some((spine, range)) = next else {
            done = Some(want);
            continue;
        };
        if engine.is_none() {
            match Engine::new(setup, traditional, no_ckip) {
                Ok(e) => {
                    shared.state.lock().unwrap().kind = Some(match &e.backend {
                        Backend::Chinese(seg) => seg.kind,
                        Backend::Korean(_) => SegmenterKind::Kiwi,
                    });
                    engine = Some(e);
                }
                Err(e) => {
                    shared.state.lock().unwrap().error = Some(e);
                    ctx.request_repaint();
                    return;
                }
            }
            // The page may have been turned meanwhile.
            continue;
        }
        let Some(ch) = chapter(spine) else {
            done = Some(want);
            continue;
        };
        let block = engine.as_ref().unwrap().cut(&ch.chars, range.clone());
        let shown = {
            let mut st = shared.state.lock().unwrap();
            st.blocks.insert((spine, range.start), Arc::new(block));
            st.want.as_ref().is_some_and(|w| {
                w.spine == spine && range.start < w.range.end && w.range.start < range.end
            })
        };
        shared.seq.fetch_add(1, Ordering::Release);
        if shown {
            ctx.request_repaint();
        }
    }
}

/// The blocks to have, most wanted first: those of the page shown, the next
/// [`AHEAD`] and the one before.
fn jobs(
    want: &Want,
    cut: &mut dyn FnMut(usize) -> Option<Arc<Vec<Range<u32>>>>,
) -> Vec<(usize, Range<u32>)> {
    let mut out = Vec::new();
    let Some(here) = cut(want.spine) else {
        return out;
    };
    let a = here.partition_point(|r| r.end <= want.range.start);
    let z = here.partition_point(|r| r.start < want.range.end).max(a);
    out.extend(here[a..z].iter().map(|r| (want.spine, r.clone())));
    let mut left = AHEAD;
    for r in here[z..].iter().take(left) {
        out.push((want.spine, r.clone()));
        left -= 1;
    }
    if left > 0
        && let Some(next) = cut(want.spine + 1)
    {
        out.extend(next.iter().take(left).map(|r| (want.spine + 1, r.clone())));
    }
    if a > 0 {
        out.push((want.spine, here[a - 1].clone()));
    } else if want.spine > 0
        && let Some(prev) = cut(want.spine - 1)
        && let Some(r) = prev.last()
    {
        out.push((want.spine - 1, r.clone()));
    }
    out
}

/// The segmenter the book was analysed with (its label; `None`: no word
/// data), as it is for text in `variant`; `no_ckip`: LTP for CKIP.
fn segmenter_kind(label: Option<&str>, variant: Variant, no_ckip: bool) -> SegmenterKind {
    let kind = label
        .map_or(SegmenterKind::Auto, crate::segmenter_by_label)
        .resolve(variant);
    if no_ckip && kind == SegmenterKind::Ckip {
        SegmenterKind::Ltp
    } else {
        kind
    }
}

/// The book's segmenter and what it needs to cut as the analysis did.
struct Engine {
    backend: Backend,
    /// The book's words and their counts; `None`: the book has no word data.
    counts: Option<HashMap<String, u32>>,
    /// The user dictionary and known words (Simplified): never split.
    protected: HashSet<String>,
    names: Option<aho_corasick::AhoCorasick>,
}

enum Backend {
    Chinese(Segmenter),
    Korean(Arc<hanstat::korean::Analyzer>),
}

impl Engine {
    /// `no_ckip`: LTP where the book was cut with CKIP.
    fn new(setup: &Setup, traditional: bool, no_ckip: bool) -> Result<Engine, String> {
        let profile = Profile::load(&setup.profile);
        let variant = match profile.as_ref().map(|p| p.variant.as_str()) {
            Some("Simplified") => Variant::Simplified,
            Some("Traditional") => Variant::Traditional,
            Some("Mixed") => Variant::Mixed,
            Some(_) => Variant::Unknown,
            None if traditional => Variant::Traditional,
            None => Variant::Simplified,
        };
        let kind = segmenter_kind(
            profile.as_ref().map(|p| p.segmenter.as_str()),
            variant,
            no_ckip,
        );
        let mut nd = chars::NormStats::default();
        let mut normal = |v: &[String]| -> Vec<String> {
            v.iter()
                .map(|w| chars::normalize(w.trim(), &mut nd))
                .filter(|w| !w.is_empty())
                .collect()
        };
        let (user, known) = (normal(&setup.user_words), normal(&setup.known_words));
        let profile_names: Vec<String> = profile
            .iter()
            .flat_map(|p| p.names.iter())
            .filter(|n| n.chars().count() >= 2)
            .cloned()
            .collect();
        let forced: Vec<String> = user.iter().chain(&profile_names).cloned().collect();
        let backend = if setup.korean || kind.is_korean() {
            Backend::Korean(hanstat::korean::Analyzer::shared(&forced)?)
        } else {
            Backend::Chinese(Segmenter::new(kind, &forced, variant)?.with_known(&known)?)
        };
        // The profile's names hold the user's words as they were when the
        // book was analysed; one forced since (from the popup) is a name too.
        let mut name_list: Vec<&String> = profile_names
            .iter()
            .chain(user.iter().filter(|w| w.chars().count() >= 2))
            .collect();
        name_list.sort_unstable();
        name_list.dedup();
        let names = (!name_list.is_empty())
            .then(|| aho_corasick::AhoCorasick::new(&name_list).ok())
            .flatten();
        Ok(Engine {
            backend,
            protected: forced
                .iter()
                .chain(&known)
                .map(|w| script::fold_t2s(w))
                .collect(),
            names,
            counts: profile.map(|p| p.words.into_iter().collect()),
        })
    }

    /// The words of `chars[range]`.
    fn cut(&self, chars: &[char], range: Range<u32>) -> Block {
        let seg = match &self.backend {
            Backend::Chinese(seg) => seg,
            Backend::Korean(analyzer) => return self.cut_korean(chars, range, analyzer),
        };
        let texts = chunks(chars, &range);
        let refs: Vec<&str> = texts.iter().map(|c| c.text.as_str()).collect();
        let toks = seg.cut_many(&refs);
        // (chunk, first and last character in it, the word)
        let mut found: Vec<(u32, u32, &str)> = Vec::new();
        for (c, toks) in texts.iter().zip(&toks) {
            let mut at = 0;
            for t in toks {
                let n = t.chars().count();
                runs(t, |from, len, w| {
                    let (a, z) = (at + from, at + from + len - 1);
                    found.push((c.src(a), c.src(z) + 1, w));
                });
                at += n;
            }
        }
        let resplit = self.resplit(&found, &refs);
        let mut ids: HashMap<&str, u32> = HashMap::new();
        let mut words: Vec<(Box<str>, bool)> = Vec::new();
        let mut tokens = Vec::with_capacity(found.len());
        let mut push = |start: u32, end: u32, w: &'_ str, id: Option<u32>| -> u32 {
            let word = id.unwrap_or_else(|| {
                words.push((w.into(), self.names.as_ref().is_some_and(|a| a.is_match(w))));
                words.len() as u32 - 1
            });
            tokens.push(Token { start, end, word });
            word
        };
        for (start, end, w) in &found {
            match resplit.get(*w) {
                // All Chinese characters, so one character each in the text.
                Some(pieces) => {
                    let mut at = *start;
                    for p in pieces {
                        let z = at + p.chars().count() as u32;
                        let id = push(at, z.min(*end), p, ids.get(p.as_str()).copied());
                        ids.insert(p, id);
                        at = z;
                    }
                }
                None => {
                    let id = push(*start, *end, w, ids.get(w).copied());
                    ids.insert(w, id);
                }
            }
        }
        Block {
            range,
            tokens,
            words,
        }
    }

    fn cut_korean(
        &self,
        chars: &[char],
        range: Range<u32>,
        analyzer: &hanstat::korean::Analyzer,
    ) -> Block {
        let mut block = Block {
            range: range.clone(),
            tokens: Vec::new(),
            words: Vec::new(),
        };
        let mut ids = HashMap::<String, u32>::new();
        let mut at = range.start;
        for paragraph in
            chars[range.start as usize..range.end as usize].split(|c| matches!(c, '\0' | '\n'))
        {
            let text: String = paragraph.iter().collect();
            let mut offsets: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
            offsets.push(text.len());
            if let Ok(analysis) = analyzer.analyze(&text) {
                for token in analysis {
                    let Some(lemma) = token.lemma() else { continue };
                    let (Ok(first), Ok(last)) = (
                        offsets.binary_search(&token.bytes.start),
                        offsets.binary_search(&token.bytes.end),
                    ) else {
                        continue;
                    };
                    let (start, end) = (at + first as u32, at + last as u32);
                    if start >= end || block.tokens.last().is_some_and(|t| start < t.end) {
                        continue;
                    }
                    let word = *ids.entry(lemma.clone()).or_insert_with(|| {
                        let name = self.names.as_ref().is_some_and(|a| {
                            a.find_iter(&lemma)
                                .any(|m| m.start() == 0 && m.end() == lemma.len())
                        });
                        block.words.push((lemma.into(), name));
                        block.words.len() as u32 - 1
                    });
                    block.tokens.push(Token { start, end, word });
                }
            }
            at += paragraph.len() as u32 + 1;
        }
        block
    }

    /// How to split the tokens the book's analysis split again: those its
    /// word counts lack ([`lexicon::resplit_map`], judged on the whole book
    /// there). Without word data, judged on this text alone.
    fn resplit(&self, found: &[(u32, u32, &str)], text: &[&str]) -> HashMap<String, Vec<String>> {
        let mut seen: HashMap<&str, u32> = HashMap::new();
        for (_, _, w) in found {
            *seen.entry(w).or_default() += 1;
        }
        let Some(book) = &self.counts else {
            let counts = seen.into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
            let protected: Vec<String> = self.protected.iter().cloned().collect();
            let text: Vec<String> = text.iter().map(|t| (*t).to_owned()).collect();
            return lexicon::resplit_map(&counts, &protected, &text);
        };
        let mut counts: HashMap<String, u32> = HashMap::new();
        let mut protected: Vec<String> = Vec::new();
        for w in seen.into_keys() {
            let n = w.chars().count();
            if n < 2
                || book.contains_key(w)
                || !w.chars().all(chars::is_han)
                || lexicon::is_dictionary_word(w)
                || self.protected.contains(&script::fold_t2s(w))
            {
                continue;
            }
            counts.insert(w.to_owned(), 1);
            // Its possible pieces: the book's frequent words by their
            // counts, its names and the user's words as protected ones.
            let at: Vec<usize> = w.char_indices().map(|(i, _)| i).chain([w.len()]).collect();
            for i in 0..n {
                for j in i + 1..=n {
                    let p = &w[at[i]..at[j]];
                    match book.get(p) {
                        Some(c) if *c >= lexicon::KEEP_MIN => {
                            counts.insert(p.to_owned(), *c);
                        }
                        Some(_) if j - i > 1 => protected.push(p.to_owned()),
                        _ if j - i > 1 && self.protected.contains(&script::fold_t2s(p)) => {
                            protected.push(p.to_owned());
                        }
                        _ => {}
                    }
                }
            }
        }
        if counts.is_empty() {
            return HashMap::new();
        }
        lexicon::resplit_map(&counts, &protected, &[])
    }
}

/// A piece of text without spaces, normalised as the analysis does.
struct Chunk {
    text: String,
    start: u32,
    /// Where each character of `text` is, if not one after another.
    map: Option<Vec<u32>>,
}

impl Chunk {
    fn src(&self, i: usize) -> u32 {
        match &self.map {
            Some(m) => m[i.min(m.len() - 1)],
            None => self.start + i as u32,
        }
    }
}

/// The pieces of `chars[range]` that have Chinese characters.
fn chunks(chars: &[char], range: &Range<u32>) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut nd = chars::NormStats::default();
    let (from, to) = (range.start as usize, range.end as usize);
    let mut at = from;
    for part in chars[from..to].split(|c| *c == '\0' || c.is_whitespace()) {
        let start = at as u32;
        at += part.len() + 1;
        if !part.iter().any(|c| chars::is_han(*c)) {
            continue;
        }
        let raw: String = part.iter().collect();
        let text = chars::normalize(&raw, &mut nd);
        if text.chars().count() == part.len() {
            out.push(Chunk {
                text,
                start,
                map: None,
            });
            continue;
        }
        // Characters were removed: one by one, to know where each came from.
        let (mut text, mut map) = (String::new(), Vec::new());
        for (i, c) in part.iter().enumerate() {
            for n in chars::normalize(c.encode_utf8(&mut [0; 4]), &mut nd).chars() {
                text.push(n);
                map.push(start + i as u32);
            }
        }
        out.push(Chunk {
            text,
            start,
            map: Some(map),
        });
    }
    out
}

/// The words in token `t`, as the analysis counts them: the runs of letters,
/// digits and Chinese characters with a Chinese character, each with its
/// first character and length.
fn runs<'a>(t: &'a str, mut f: impl FnMut(usize, usize, &'a str)) {
    let word = |c: char| {
        matches!(
            chars::classify(c),
            Class::Han | Class::Letter | Class::Digit
        )
    };
    // (first character, its byte, characters, any Chinese)
    let mut open: Option<(usize, usize, usize, bool)> = None;
    for (i, (b, c)) in t.char_indices().enumerate() {
        if word(c) {
            let o = open.get_or_insert((i, b, 0, false));
            o.2 += 1;
            o.3 |= chars::is_han(c);
        } else if let Some((i0, b0, n, true)) = open.take() {
            f(i0, n, &t[b0..b]);
        }
    }
    if let Some((i0, b0, n, true)) = open {
        f(i0, n, &t[b0..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars_of(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    fn block(words: &[(&str, bool)]) -> Arc<Block> {
        let mut at = 0;
        let tokens = words
            .iter()
            .enumerate()
            .map(|(i, (w, _))| {
                let n = w.chars().count() as u32;
                at += n;
                Token {
                    start: at - n,
                    end: at,
                    word: i as u32,
                }
            })
            .collect();
        Arc::new(Block {
            range: 0..at,
            tokens,
            words: words.iter().map(|(w, n)| ((*w).into(), *n)).collect(),
        })
    }

    fn knowledge(words: &[(&str, Status)]) -> Arc<Knowledge> {
        let mut k = Knowledge::empty(true);
        k.from_anki = true;
        k.words = words.iter().map(|(w, s)| ((*w).to_owned(), *s)).collect();
        Arc::new(k)
    }

    fn words(mode: Mode) -> Words {
        let ctx = egui::Context::default();
        let mut w = Words::new(Arc::default(), Arc::default(), false, &ctx);
        w.settings = MarkSettings {
            mode,
            statuses: [true; 5],
            ..Default::default()
        };
        w
    }

    /// The marked words of `b` and their colours.
    fn marks(w: &Words, b: &Arc<Block>) -> Vec<(Range<u32>, usize)> {
        w.spans(std::slice::from_ref(b), &b.range, &[])
    }

    #[test]
    fn cuts_tile_the_text_at_paragraph_ends() {
        let para = "字".repeat(400) + "\0";
        let text = chars_of(&para.repeat(9));
        let c = cuts(&text);
        assert!(c.len() > 1);
        assert_eq!((c[0].start, c.last().unwrap().end), (0, text.len() as u32));
        for p in c.windows(2) {
            assert_eq!(p[0].end, p[1].start);
            assert_eq!(text[p[0].end as usize - 1], '\0');
        }
        assert!(cuts(&[]).is_empty());
        // One long paragraph is one block.
        assert_eq!(cuts(&chars_of(&"字".repeat(5000))).len(), 1);
    }

    #[test]
    fn chunks_keep_their_place() {
        // A zero-width space and a variation selector are removed.
        let text = chars_of("ab\0你\u{200b}好 世\u{fe00}界\0");
        let v = chunks(&text, &(0..text.len() as u32));
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].text, "你好");
        assert_eq!((v[0].src(0), v[0].src(1)), (3, 5));
        assert_eq!(v[1].text, "世界");
        assert_eq!((v[1].src(0), v[1].src(1)), (7, 9));
        // Only the range asked for.
        let text = chars_of("你好\0世界\0");
        let v = chunks(&text, &(3..6));
        assert_eq!((v.len(), v[0].text.as_str(), v[0].start), (1, "世界", 3));
    }

    #[test]
    fn tokens_glued_to_punctuation() {
        let mut got = Vec::new();
        runs("“T恤，abc好", |a, n, w| got.push((a, n, w.to_owned())));
        assert_eq!(got, [(1, 2, "T恤".to_owned()), (4, 4, "abc好".to_owned())]);
    }

    #[test]
    fn unknown_words_but_not_names() {
        let b = block(&[
            ("我", false),
            ("白柳", true),
            ("凝视", false),
            ("书", false),
        ]);
        let mut w = words(Mode::Unknown);
        w.set_known(Some(&knowledge(&[
            ("我", Status::Listed),
            ("书", Status::Learning),
        ])));
        assert_eq!(marks(&w, &b), [(3..5, 0), (5..6, 0)]);
        // Spoiler text is never marked.
        assert!(
            w.spans(&[b], &(0..6), std::slice::from_ref(&(3..6)))
                .is_empty()
        );
    }

    #[test]
    fn anki_statuses() {
        let b = block(&[
            ("甲", false),
            ("乙", false),
            ("丙", false),
            ("丁", false),
            ("戊", false),
            ("己", false),
        ]);
        let mut w = words(Mode::Anki);
        let a = knowledge(&[
            ("乙", Status::New),
            ("丙", Status::Learning),
            ("丁", Status::Young),
            ("戊", Status::Mature),
        ]);
        // In the merged words a list makes 乙 and 己 known: 乙 still shows
        // its status in Anki, and 己 isn't one to learn.
        w.set_known(Some(&knowledge(&[
            ("乙", Status::Listed),
            ("己", Status::Listed),
        ])));
        w.set_anki(Some(&a), false);
        let all: Vec<usize> = marks(&w, &b).into_iter().map(|m| m.1).collect();
        assert_eq!(all, [0, 1, 2, 3, 4]);
        w.settings.statuses = [false, true, false, false, true];
        let some: Vec<usize> = marks(&w, &b).into_iter().map(|m| m.1).collect();
        assert_eq!(some, [1, 4]);
        // Added from the popup: new, until the collection is read again.
        w.add_new("甲");
        assert_eq!(marks(&w, &b)[0], (0..1, 1));
        w.set_anki(Some(&knowledge(&[])), false);
        assert!(w.added.is_empty());
    }

    #[test]
    fn the_word_around_a_character() {
        let b = block(&[
            ("林黛玉", true),
            ("想", false),
            ("到", false),
            ("了", false),
        ]);
        let mut w = words(Mode::Off);
        w.shared.state.lock().unwrap().blocks.insert((3, 0), b);
        assert_eq!(w.word_around(3, 0), Some(0..3));
        assert_eq!(w.word_around(3, 2), Some(0..3));
        assert_eq!(w.word_around(3, 3), Some(3..4));
        assert_eq!(w.word_around(3, 6), None);
        assert_eq!(w.word_around(4, 0), None);
        // Where the words end, from the character asked on (for words
        // written apart).
        assert_eq!(w.word_here(3, 0).unwrap().ends, [3, 4, 5, 6]);
        assert_eq!(w.word_here(3, 1).unwrap().ends, [2, 3, 4, 5]);
        assert_eq!(w.word_here(3, 3).unwrap().ends, [1, 2, 3]);
        // The user's words the segmenter split are one, marks on or off.
        w.set_known(Some(&knowledge(&[("想到", Status::Young)])));
        assert_eq!(w.word_around(3, 4), Some(3..5));
        assert_eq!(w.word_around(3, 5), Some(5..6));
        assert_eq!(w.word_here(3, 3).unwrap().ends, [2, 3]);
        // A block cut since is seen.
        w.shared
            .state
            .lock()
            .unwrap()
            .blocks
            .insert((4, 0), block(&[("宝玉", true)]));
        w.shared.seq.fetch_add(1, Ordering::Release);
        assert_eq!(w.word_around(4, 1), Some(0..2));
    }

    #[test]
    fn the_popup_never_cuts_with_ckip() {
        use SegmenterKind as K;
        let ckip = K::Ckip.label();
        let auto = K::Auto.label();
        assert_eq!(
            segmenter_kind(Some(ckip), Variant::Simplified, false),
            K::Ckip
        );
        assert_eq!(
            segmenter_kind(Some(ckip), Variant::Simplified, true),
            K::Ltp
        );
        assert_eq!(
            segmenter_kind(Some(auto), Variant::Traditional, false),
            K::Ckip
        );
        assert_eq!(
            segmenter_kind(Some(auto), Variant::Traditional, true),
            K::Ltp
        );
        assert_eq!(segmenter_kind(None, Variant::Traditional, true), K::Ltp);
        assert_eq!(segmenter_kind(None, Variant::Simplified, false), K::Ltp);
        let jieba = K::Jieba.label();
        assert_eq!(
            segmenter_kind(Some(jieba), Variant::Traditional, true),
            K::Jieba
        );
    }

    #[test]
    fn the_users_words_join_split_tokens() {
        let b = block(&[("想", false), ("到", false), ("了", false)]);
        let mut w = words(Mode::Unknown);
        w.set_known(Some(&knowledge(&[("了", Status::Mature)])));
        assert_eq!(marks(&w, &b), [(0..1, 0), (1..2, 0)]);
        w.set_known(Some(&knowledge(&[
            ("想到", Status::Young),
            ("了", Status::Mature),
        ])));
        assert!(marks(&w, &b).is_empty());
        w.set_known(Some(&knowledge(&[
            ("想", Status::Mature),
            ("到", Status::Mature),
            ("想到", Status::New),
            ("了", Status::Mature),
        ])));
        assert_eq!(marks(&w, &b), [(0..2, 0)]);
    }

    #[test]
    fn jobs_start_at_the_page_and_cross_chapters() {
        let mut cut = |s: usize| -> Option<Arc<Vec<Range<u32>>>> {
            match s {
                0 => Some(Arc::new(vec![0..10, 10..20])),
                1 => Some(Arc::new(vec![0..10, 10..20, 20..30])),
                2 => None,
                _ => Some(Arc::new(vec![])),
            }
        };
        let want = |spine, range| Want {
            spine,
            range,
            built: 0,
        };
        assert_eq!(
            jobs(&want(0, 12..18), &mut cut),
            [(0, 10..20), (1, 0..10), (1, 10..20), (0, 0..10)]
        );
        assert_eq!(
            jobs(&want(1, 5..15), &mut cut),
            [(1, 0..10), (1, 10..20), (1, 20..30), (0, 10..20)]
        );
        assert!(jobs(&want(2, 0..5), &mut cut).is_empty());
    }

    #[test]
    fn blocks_cover_a_page_or_not() {
        let b = |r: Range<u32>| {
            Arc::new(Block {
                range: r,
                tokens: Vec::new(),
                words: Vec::new(),
            })
        };
        let mut m = BTreeMap::new();
        m.insert((1, 0), b(0..10));
        m.insert((1, 20), b(20..30));
        m.insert((2, 0), b(0..10));
        let over = |r: Range<u32>| {
            let (v, all) = blocks_over(&m, 1, &r);
            (v.len(), all)
        };
        assert_eq!(over(2..8), (1, true));
        assert_eq!(over(5..15), (1, false));
        assert_eq!(over(12..18), (0, false));
        assert_eq!(over(15..25), (1, false));
        assert_eq!(over(25..40), (1, false));
        assert_eq!(over(0..0), (0, true));
    }

    /// The whole of a Library book cut as the reader does, against the
    /// words its analysis counted (`READER_EPUB`, `READER_PROFILE`).
    #[test]
    #[ignore = "needs READER_EPUB, READER_PROFILE and the segmenter's model"]
    fn agrees_with_the_library() {
        use std::time::{Duration, Instant};
        let env = |k| std::env::var(k).expect(k);
        let epub = super::super::epub::Epub::open(env("READER_EPUB").as_ref()).unwrap();
        let setup = Setup {
            profile: env("READER_PROFILE").into(),
            user_words: std::env::var("READER_USER_WORDS")
                .ok()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map(|s| s.lines().map(str::to_owned).collect())
                .unwrap_or_default(),
            ..Default::default()
        };
        let t = Instant::now();
        let e = Engine::new(&setup, false, false).unwrap();
        eprintln!("engine: {:?}", t.elapsed());
        let mut sheets = super::super::tree::SheetCache::default();
        let mut got: HashMap<String, u32> = HashMap::new();
        let (mut n, mut spent, mut worst) = (0, Duration::ZERO, Duration::ZERO);
        for path in &epub.spine {
            let ch = super::super::tree::build(&epub, path, &mut sheets);
            for r in cuts(&ch.chars) {
                let t = Instant::now();
                let b = e.cut(&ch.chars, r);
                let t = t.elapsed();
                n += 1;
                spent += t;
                worst = worst.max(t);
                for k in &b.tokens {
                    let w = &b.words[k.word as usize].0;
                    *got.entry(w.to_string()).or_default() += 1;
                    let text: String = ch.chars[k.start as usize..k.end as usize].iter().collect();
                    let text = chars::normalize(&text, &mut Default::default());
                    assert_eq!(&*text, &**w, "a token is where its word is");
                }
            }
        }
        eprintln!("{n} blocks, {:?} each, worst {worst:?}", spent / n);
        let book = e.counts.as_ref().unwrap();
        let total: u64 = book.values().map(|n| *n as u64).sum();
        let ours: u64 = got.values().map(|n| *n as u64).sum();
        let same: u64 = book
            .iter()
            .map(|(w, n)| (*n).min(got.get(w).copied().unwrap_or(0)) as u64)
            .sum();
        let mut off: Vec<(i64, &str)> = got
            .iter()
            .map(|(w, n)| {
                (
                    *n as i64 - book.get(w).copied().unwrap_or(0) as i64,
                    w.as_str(),
                )
            })
            .collect();
        off.sort_by_key(|x| -x.0.abs());
        eprintln!(
            "library {total}, reader {ours}, same {same}; most off {:?}",
            &off[..10]
        );
        assert!(same as f64 / total as f64 > 0.98, "{same} of {total}");
    }
}
