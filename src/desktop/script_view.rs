//! The reader's 简/繁 switch (Aa menu): shows a Chinese book in the other script.
//!
//! The first click converts the whole book with `hanconv` (book-level evidence needs all of it) in
//! the background and caches the result on disk; later clicks swap each chapter's text in place.
//! A book is never converted towards its own script: the original is kept and shown again.
//! Conversion keeps one character for one character with the same UTF-8 length, so every byte
//! offset the reader keeps (pages, places, search hits, read-aloud ranges) stays valid. Lookups,
//! word marks and saved words read the original text ([`ChapterView::original_text`]).
use hanstat_reading_core::lang::Lang;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use hanconv::{Direction, Style};
use hanstat_sync::lan::ScriptMark;
use serde::{Deserialize, Serialize};

use crate::store::{ChapterBlock, ChapterView, OpenBook, TocItem};

/// The converted-text side of an open book.
#[derive(Clone, Default)]
pub struct ScriptState {
    pub conversion: Option<Arc<Conversion>>,
    /// The converted text is on screen.
    pub shown: bool,
    /// A conversion is running.
    pub busy: bool,
    /// The TOC as the book has it, while the converted labels are shown.
    pub toc_original: Option<Arc<Vec<TocItem>>>,
}

/// The texts of one chapter that are shown converted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChapterText {
    pub label: String,
    pub page_header: Option<String>,
    /// The `ChapterBlock::Heading` texts, in block order.
    pub headings: Vec<String>,
    pub paragraphs: Vec<String>,
}

impl ChapterText {
    pub fn of(ch: &ChapterView) -> ChapterText {
        ChapterText {
            label: ch.label.clone(),
            page_header: ch.page_header.clone(),
            headings: ch
                .blocks
                .iter()
                .filter_map(|b| match b {
                    ChapterBlock::Heading { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect(),
            paragraphs: ch.paragraphs.clone(),
        }
    }

    fn lines(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.label.as_str())
            .chain(self.page_header.as_deref())
            .chain(self.headings.iter().map(String::as_str))
            .chain(self.paragraphs.iter().map(String::as_str))
    }

    /// Same shape and the same byte length line by line: `other` is a conversion of this text.
    fn fits(&self, other: &ChapterText) -> bool {
        self.page_header.is_some() == other.page_header.is_some()
            && self.headings.len() == other.headings.len()
            && self.paragraphs.len() == other.paragraphs.len()
            && self
                .lines()
                .zip(other.lines())
                .all(|(a, b)| a.len() == b.len())
    }

    fn apply(&self, ch: &mut ChapterView) {
        ch.label.clone_from(&self.label);
        ch.page_header.clone_from(&self.page_header);
        let mut headings = self.headings.iter();
        for b in &mut ch.blocks {
            if let ChapterBlock::Heading { text, .. } = b
                && let Some(h) = headings.next()
            {
                text.clone_from(h);
            }
        }
        ch.paragraphs.clone_from(&self.paragraphs);
    }
}

/// A whole book converted to the other script.
#[derive(Serialize, Deserialize)]
pub struct Conversion {
    /// `s2tw` or `tw2s`.
    pub direction: String,
    /// Per `OpenBook::chapters` index.
    pub chapters: Vec<Option<ChapterText>>,
    /// Per `OpenBook::toc` entry.
    pub toc: Vec<String>,
}

impl Conversion {
    /// Shows chapter `idx` converted, if it is not already and the conversion fits its text.
    pub fn show(&self, idx: usize, ch: &mut ChapterView) {
        if ch.original.is_some() || !ch.loaded {
            return;
        }
        let Some(Some(conv)) = self.chapters.get(idx) else {
            return;
        };
        let original = ChapterText::of(ch);
        if original.fits(conv) {
            conv.apply(ch);
            ch.original = Some(Arc::new(original));
        }
    }

    /// Every loaded chapter's text fits (a stale cache does not).
    fn fits(&self, chapters: &[ChapterView]) -> bool {
        self.chapters.len() == chapters.len()
            && chapters
                .iter()
                .zip(&self.chapters)
                .all(|(ch, conv)| match conv {
                    Some(c) if ch.loaded => ChapterText::of(ch).fits(c),
                    Some(_) => true,
                    None => !ch.loaded,
                })
    }
}

/// Shows the original text of a chapter again.
pub fn show_original(ch: &mut ChapterView) {
    if let Some(o) = ch.original.take() {
        o.apply(ch);
    }
}

impl ChapterView {
    /// The book's own text under the shown slice `shown` of `paragraphs[para]` starting at byte
    /// `start`: what lookups, word marks and saved words read. `shown` itself when not converted.
    pub fn original_text<'a>(&'a self, para: usize, start: usize, shown: &'a str) -> &'a str {
        self.original
            .as_ref()
            .and_then(|o| o.paragraphs.get(para))
            .and_then(|p| p.get(start..start + shown.len()))
            .unwrap_or(shown)
    }

    /// The book's own paragraph that the shown slice `shown`, starting at byte `start` of
    /// `paragraphs[para]`, is a part of, and the byte the returned text starts at (0). A page can
    /// end inside a word, so words are looked for in the whole paragraph. `shown` and `start` when
    /// it is not text of that paragraph.
    pub fn whole_text<'a>(&'a self, para: usize, start: usize, shown: &'a str) -> (&'a str, usize) {
        let is_part = self
            .paragraphs
            .get(para)
            .and_then(|p| p.get(start..start + shown.len()))
            == Some(shown);
        match self.original_paragraph(para) {
            Some(whole) if is_part => (whole, 0),
            _ => (self.original_text(para, start, shown), start),
        }
    }

    /// The book's own text of paragraph `para`.
    pub fn original_paragraph(&self, para: usize) -> Option<&String> {
        match &self.original {
            Some(o) => o.paragraphs.get(para),
            None => self.paragraphs.get(para),
        }
    }
}

/// The conversion that shows `chapters` in the other script: `None` for a book with too little
/// Chinese to tell (non-Chinese books never get the switch). Reads the original text only.
pub fn book_direction(chapters: &[ChapterView]) -> Option<Direction> {
    let texts = chapters.iter().filter(|c| c.loaded).flat_map(|ch| {
        ch.original
            .as_ref()
            .map_or(&ch.paragraphs, |o| &o.paragraphs)
            .iter()
            .map(String::as_str)
    });
    hanstat_reading_core::script::detect_direction(texts).map(|d| match d {
        hanstat_reading_core::script::ScriptDirection::S2tw => Direction::S2tw,
        hanstat_reading_core::script::ScriptDirection::Tw2s => Direction::Tw2s,
    })
}

/// Like [`book_direction`], but when the loaded chapters (e.g. a short cover or frontmatter)
/// don't carry enough Chinese to classify the script, probes up to 200 KB of unloaded EPUB
/// spine chapters so the 简↔繁 toggle is still immediately available.
pub fn book_direction_probing_epub(
    chapters: &[ChapterView],
    epub: Option<&std::sync::Arc<hanstat_reading_core::epub::Epub>>,
) -> Option<Direction> {
    if let Some(dir) = book_direction(chapters) {
        return Some(dir);
    }
    let epub = epub?;
    const PROBE_BUDGET_BYTES: usize = 200 * 1024;
    let mut probed = Vec::new();
    let mut total_bytes = 0usize;
    for ch in chapters {
        if total_bytes >= PROBE_BUDGET_BYTES {
            break;
        }
        if ch.loaded {
            for p in ch
                .original
                .as_ref()
                .map_or(&ch.paragraphs, |o| &o.paragraphs)
            {
                total_bytes += p.len();
                probed.push(p.clone());
            }
            continue;
        }
        if let Some(href) = ch.spine_href.as_deref()
            && let Some(bytes) = epub.read(href)
        {
            let slice = &bytes[..bytes
                .len()
                .min(PROBE_BUDGET_BYTES.saturating_sub(total_bytes))];
            let text = String::from_utf8_lossy(slice).into_owned();
            total_bytes += text.len();
            probed.push(text);
        }
    }
    hanstat_reading_core::script::detect_direction(probed.iter().map(String::as_str)).map(|d| {
        match d {
            hanstat_reading_core::script::ScriptDirection::S2tw => Direction::S2tw,
            hanstat_reading_core::script::ScriptDirection::Tw2s => Direction::Tw2s,
        }
    })
}

fn to_core_dir(d: Direction) -> hanstat_reading_core::script::ScriptDirection {
    match d {
        Direction::S2tw => hanstat_reading_core::script::ScriptDirection::S2tw,
        Direction::Tw2s => hanstat_reading_core::script::ScriptDirection::Tw2s,
    }
}

/// The button's label: the script the book is shown in after the click.
pub fn target_label(d: Direction) -> &'static str {
    to_core_dir(d).target_label()
}

/// The script the book is shown in after the click, in words (the Aa menu caption).
pub fn target_name(d: Direction) -> &'static str {
    to_core_dir(d).target_name()
}

fn style(official: bool) -> Style {
    if official {
        Style::Model
    } else {
        Style::Common
    }
}

fn cache_path(book_id: &str, d: Direction, official: bool) -> PathBuf {
    let safe = hanstat_reading_core::script::sanitize_cache_key(book_id);
    hanstat::models::cache_dir()
        .join("script")
        .join(hanstat_reading_core::script::cache_filename(
            &safe,
            to_core_dir(d),
            official,
            hanconv::version(),
        ))
}

/// What a conversion needs from the open book (taken on the UI thread).
pub struct Job {
    pub book_id: String,
    /// `None`: decide from the whole book once it is built (a book opened on its cover).
    pub direction: Option<Direction>,
    pub official: bool,
    pub chapters: Arc<Vec<ChapterView>>,
    pub epub: Option<Arc<hanstat_reading_core::epub::Epub>>,
    pub lang: Lang,
    pub toc: Arc<Vec<TocItem>>,
}

/// The result: the conversion, and chapters that had to be built for it (to install as hydrated).
pub struct Done {
    pub conversion: Conversion,
    pub hydrated: Vec<(usize, ChapterView)>,
}

impl Job {
    pub fn of(open: &OpenBook, direction: Option<Direction>, official: bool) -> Job {
        Job {
            book_id: open.id.clone(),
            direction,
            official,
            chapters: Arc::clone(&open.chapters),
            epub: open.epub.clone(),
            lang: open.lang,
            toc: Arc::clone(open.script.toc_original.as_ref().unwrap_or(&open.toc)),
        }
    }

    /// Off the UI thread: builds the unloaded chapters, then reads the cache or converts.
    pub fn run(self) -> Result<Done, String> {
        if !self.lang.is_zh() {
            return Err("Script conversion is only available for Chinese books.".into());
        }
        let mut chapters: Vec<ChapterView> = self.chapters.iter().cloned().collect();
        for ch in &mut chapters {
            show_original(ch);
        }
        let mut hydrated = Vec::new();
        if let Some(epub) = &self.epub {
            let mut sheets = hanstat_reading_core::tree::SheetCache::default();
            for (i, ch) in chapters.iter_mut().enumerate() {
                if !ch.loaded
                    && let Some(href) = ch.spine_href.clone()
                {
                    *ch = crate::store::build_epub_chapter_view(
                        epub,
                        ch.spine_idx,
                        &href,
                        self.lang,
                        &mut sheets,
                    );
                    hydrated.push((i, ch.clone()));
                }
            }
        }
        let direction = match self.direction.or_else(|| book_direction(&chapters)) {
            Some(d) => d,
            None => {
                return Err(
                    "This book has too little Chinese text to show in the other script.".into(),
                );
            }
        };
        let path = cache_path(&self.book_id, direction, self.official);
        if let Some(conversion) =
            read_cache(&path).filter(|c| c.fits(&chapters) && c.toc.len() == self.toc.len())
        {
            return Ok(Done {
                conversion,
                hydrated,
            });
        }
        let texts: Vec<Option<ChapterText>> = chapters
            .iter()
            .map(|c| c.loaded.then(|| ChapterText::of(c)))
            .collect();
        let mut lines: Vec<&str> = Vec::new();
        for t in texts.iter().flatten() {
            lines.extend(t.lines());
        }
        lines.extend(self.toc.iter().map(|t| t.label.as_str()));
        let started = std::time::Instant::now();
        let conv = hanconv::Converter::embedded().map_err(|e| format!("Converter: {e}"))?;
        let mut out =
            hanconv::reader::convert_lines(&conv, &lines, direction, style(self.official))
                .into_iter();
        drop(conv);
        let mut next = || out.next().unwrap_or_default();
        let chapters_out = texts
            .iter()
            .map(|t| {
                t.as_ref().map(|t| ChapterText {
                    label: next(),
                    page_header: t.page_header.as_ref().map(|_| next()),
                    headings: t.headings.iter().map(|_| next()).collect(),
                    paragraphs: t.paragraphs.iter().map(|_| next()).collect(),
                })
            })
            .collect();
        let toc = self.toc.iter().map(|_| next()).collect();
        let conversion = Conversion {
            direction: direction.name().to_owned(),
            chapters: chapters_out,
            toc,
        };
        eprintln!(
            "script: converted {} lines ({}) in {:.2}s",
            lines.len(),
            direction.name(),
            started.elapsed().as_secs_f64()
        );
        write_cache(&path, &conversion);
        Ok(Done {
            conversion,
            hydrated,
        })
    }
}

fn read_cache(path: &std::path::Path) -> Option<Conversion> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&zstd::decode_all(&bytes[..]).ok()?).ok()
}

fn write_cache(path: &std::path::Path, c: &Conversion) {
    let Some(dir) = path.parent() else { return };
    let _ = std::fs::create_dir_all(dir);
    if let Some(stem) = path.file_name().and_then(|n| n.to_str())
        && let Some(book) = stem.split('-').next()
    {
        hanstat_reading_core::script::prune_stale_cache(dir, book, path);
    }
    if let Ok(json) = serde_json::to_vec(c)
        && let Ok(z) = zstd::encode_all(&json[..], 3)
    {
        let _ = hanstat::saver::write(path, z);
    }
}

/// Shows the text of a note card converted.
pub fn convert_note(note: &mut ChapterView, direction: &str, official: bool) {
    let (Ok(direction), Ok(conv)) = (Direction::parse(direction), hanconv::Converter::embedded())
    else {
        return;
    };
    let original = ChapterText::of(note);
    let paragraphs =
        hanconv::reader::convert_lines(&conv, &original.paragraphs, direction, style(official));
    let converted = ChapterText {
        paragraphs,
        ..original.clone()
    };
    if original.fits(&converted) {
        converted.apply(note);
        note.original = Some(Arc::new(original));
    }
}

/// Swaps the open book to the converted text (true) or back to its own (false).
pub fn set_shown(open: &mut OpenBook, shown: bool) {
    let Some(conv) = open.script.conversion.clone() else {
        return;
    };
    let chapters = Arc::make_mut(&mut open.chapters);
    if shown {
        for (i, ch) in chapters.iter_mut().enumerate() {
            conv.show(i, ch);
        }
        if open.script.toc_original.is_none() && conv.toc.len() == open.toc.len() {
            let original = Arc::clone(&open.toc);
            let converted: Vec<TocItem> = original
                .iter()
                .zip(&conv.toc)
                .map(|(t, l)| TocItem {
                    label: l.clone(),
                    ..t.clone()
                })
                .collect();
            open.toc = Arc::new(converted);
            open.script.toc_original = Some(original);
        }
    } else {
        for ch in chapters.iter_mut() {
            show_original(ch);
        }
        if let Some(t) = open.script.toc_original.take() {
            open.toc = t;
        }
    }
    open.script.shown = shown;
}

/// Per-book on/off state with when it changed (`reader-script.json` in the
/// app folder); synced over LAN and Dropbox in the book's shelf entry.
#[derive(Default, Serialize, Deserialize)]
pub struct SavedState {
    #[serde(default)]
    pub books: BTreeMap<String, ScriptMark>,
}

impl SavedState {
    fn path() -> PathBuf {
        hanstat::models::app_dir().join("reader-script.json")
    }

    pub fn load() -> SavedState {
        hanstat::saver::read(&Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn shown(&self, book_id: &str) -> bool {
        self.books.get(book_id).is_some_and(|m| m.shown)
    }

    pub fn mark(&self, book_id: &str) -> Option<ScriptMark> {
        self.books.get(book_id).copied()
    }

    /// A click: stamped now. Read again first so a sync written meanwhile is kept.
    pub fn set(&mut self, book_id: &str, shown: bool) {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        *self = Self::load();
        self.books
            .insert(book_id.to_owned(), ScriptMark { shown, at });
        self.save();
    }

    /// A synced mark, taken when newer than this device's. True when it was taken.
    pub fn merge(book_id: &str, incoming: ScriptMark) -> bool {
        let mut state = Self::load();
        if !ScriptMark::newer(state.mark(book_id), incoming) {
            return false;
        }
        state.books.insert(book_id.to_owned(), incoming);
        state.save();
        true
    }

    /// Migrate a book's saved 简/繁 view mark when a book is rekeyed (rebuilt/replaced).
    pub fn rekey(old_id: &str, new_id: &str) -> bool {
        if old_id.is_empty() || new_id.is_empty() || old_id == new_id {
            return false;
        }
        let mut state = Self::load();
        let Some(old_mark) = state.books.remove(old_id) else {
            return false;
        };
        if ScriptMark::newer(state.mark(new_id), old_mark) {
            state.books.insert(new_id.to_owned(), old_mark);
        }
        state.save();
        true
    }

    fn save(&self) {
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = hanstat::saver::write(&Self::path(), json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_script_mark_round_trips_and_old_peers_omit_it() {
        let meta = hanstat_sync::lan::ShelfMeta {
            read: Some(true),
            script: Some(ScriptMark {
                shown: true,
                at: 1_765_700_000_000,
            }),
            ..Default::default()
        };
        let json = serde_json::to_string(&meta).unwrap();
        assert!(json.contains(r#""script":{"shown":true,"at":1765700000000}"#));
        assert_eq!(
            serde_json::from_str::<hanstat_sync::lan::ShelfMeta>(&json).unwrap(),
            meta
        );
        // An older peer sends no mark and never sees one it cannot read.
        let old: hanstat_sync::lan::ShelfMeta = serde_json::from_str(
            r#"{"title":null,"series":null,"series_index_tenths":null,"read":false}"#,
        )
        .unwrap();
        assert_eq!(old.script, None);
        assert!(!serde_json::to_string(&old).unwrap().contains("script"));
        let local = Some(ScriptMark {
            shown: true,
            at: 10,
        });
        assert!(ScriptMark::newer(
            None,
            ScriptMark {
                shown: false,
                at: 1
            }
        ));
        assert!(ScriptMark::newer(
            local,
            ScriptMark {
                shown: false,
                at: 11
            }
        ));
        assert!(!ScriptMark::newer(
            local,
            ScriptMark {
                shown: false,
                at: 10
            }
        ));
    }

    fn chapter(paragraphs: &[&str], heading: &str) -> ChapterView {
        ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: heading.to_owned(),
            page_header: None,
            layout: Vec::new(),
            page_breaks: Vec::new(),
            has_indents: false,
            paragraphs: paragraphs.iter().map(|s| (*s).to_owned()).collect(),
            blocks: std::iter::once(ChapterBlock::Heading {
                text: heading.to_owned(),
                uncounted: false,
                start_em: 0.0,
                align: crate::store::ParaAlign::Start,
                pictures: Vec::new(),
            })
            .chain((0..paragraphs.len()).map(|i| ChapterBlock::Paragraph {
                para_idx: i,
                uncounted: false,
                spoiler: false,
            }))
            .collect(),
            char_count: 0,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            ..Default::default()
        }
    }

    #[test]
    fn convert_swap_and_restore() {
        let ch = chapter(
            &["他们说着话，头发干了。", "后来吃了一碗面。"],
            "第一章 后来",
        );
        assert_eq!(
            book_direction(std::slice::from_ref(&ch)),
            None,
            "too little evidence"
        );
        let book: Vec<ChapterView> = (0..8).map(|_| ch.clone()).collect();
        assert_eq!(book_direction(&book), Some(Direction::S2tw));
        let conv = hanconv::Converter::embedded().unwrap();
        let text = ChapterText::of(&ch);
        let out = hanconv::reader::convert_lines(
            &conv,
            &text.lines().collect::<Vec<_>>(),
            Direction::S2tw,
            Style::Common,
        );
        let conversion = Conversion {
            direction: "s2tw".into(),
            chapters: vec![Some(ChapterText {
                label: out[0].clone(),
                page_header: None,
                headings: vec![out[1].clone()],
                paragraphs: out[2..].to_vec(),
            })],
            toc: Vec::new(),
        };
        let mut shown = ch.clone();
        conversion.show(0, &mut shown);
        assert_eq!(
            shown.paragraphs,
            ["他們說著話，頭髮乾了。", "後來吃了一碗麵。"]
        );
        assert_eq!(shown.label, "第一章 後來");
        assert!(
            matches!(&shown.blocks[0], ChapterBlock::Heading { text, .. } if text == "第一章 後來")
        );
        // Lookups read the book's own text at the same byte offsets.
        let slice = &shown.paragraphs[0][6..];
        assert_eq!(shown.original_text(0, 6, slice), "说着话，头发干了。");
        // Words are looked for in the whole paragraph the slice is a part of.
        assert_eq!(shown.whole_text(0, 6, slice), ("他们说着话，头发干了。", 0));
        assert_eq!(shown.whole_text(0, 6, "別的"), ("说着", 6));
        assert_eq!(shown.whole_text(9, 6, "別的"), ("別的", 6));
        assert_eq!(
            book_direction(&[
                shown.clone(),
                shown.clone(),
                shown.clone(),
                shown.clone(),
                shown.clone(),
                shown.clone(),
                shown.clone(),
                shown.clone()
            ]),
            Some(Direction::S2tw),
            "decided on the original"
        );
        show_original(&mut shown);
        assert_eq!(shown.paragraphs, ch.paragraphs);
        assert!(shown.original.is_none());
        // A conversion of other text is not applied.
        let other = chapter(&["别的内容。"], "第二章");
        let mut o = other.clone();
        conversion.show(0, &mut o);
        assert_eq!(o.paragraphs, other.paragraphs);
    }
}
