//! Where a layout shows a chapter from. The place that is saved, synced and
//! restored is a source position: an index into the shared text of the chapter
//! (`tree::Chapter::chars`), the same on every device. Counted characters (what
//! progress is measured in) and UTF-16 offsets (what notes and bookmarks are
//! stored in) are only ever converted from and to it here.

use crate::reader_state::{PageItem, PageSlice};
use crate::store::{ChapterBlock, ChapterView};
use crate::vn::{VnSlide, VnSlideKind};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::tree;

impl ChapterView {
    /// Fill in what the conversions need, from the text of the chapter and the
    /// source position of each counted character in it.
    pub fn index_text(&mut self, chars: &[char], counted_to_source: Vec<u32>) {
        self.counted_to_source = counted_to_source;
        self.source_len = chars.len() as u32;
        self.wide = (0..self.source_len)
            .filter(|&at| chars[at as usize].len_utf16() == 2)
            .collect();
    }

    /// The same for a chapter that has no shared text: its paragraphs, each
    /// followed by one character.
    pub fn index_own_text(&mut self, lang: Lang) {
        let mut chars = Vec::new();
        self.para_utf16_starts.clear();
        let mut start = 0;
        for text in &self.paragraphs {
            self.para_utf16_starts.push(start);
            start += text.encode_utf16().count() as u32 + 1;
            chars.extend(text.chars().chain(['\0']));
        }
        let counted = tree::counted_sources(lang, &chars, |_| false);
        self.index_text(&chars, counted);
    }

    /// Other devices have the same source positions for this chapter.
    pub fn is_shared(&self) -> bool {
        self.loaded && self.spine_href.is_some()
    }

    pub fn utf16_for_source(&self, source: u32) -> u32 {
        source + self.wide.partition_point(|&w| w < source) as u32
    }

    pub fn source_for_utf16(&self, utf16: u32) -> u32 {
        let mut before = 0;
        // The second half of a character belongs to that character.
        while self
            .wide
            .get(before as usize)
            .is_some_and(|w| w + before < utf16)
        {
            before += 1
        }
        (utf16 - before).min(self.source_len)
    }

    /// How many characters (words in Latin script) are counted before `source`.
    pub fn counted_before(&self, source: u32) -> u64 {
        self.counted_to_source.partition_point(|&at| at < source) as u64
    }

    /// Where the counted character number `counted` is.
    pub fn source_for_counted(&self, counted: u64) -> u32 {
        if counted == 0 {
            return 0;
        }
        let at = self.counted_to_source.get(counted as usize);
        at.copied().unwrap_or(self.source_len)
    }

    pub fn source_for_para_byte(&self, para: usize, byte: usize) -> u32 {
        self.source_for_utf16(self.utf16_for_para_byte(para, byte))
    }

    /// The words at `source`. A heading and the end of a paragraph give the
    /// start of the next paragraph.
    pub fn para_and_byte_for_source(&self, source: u32) -> (usize, usize) {
        let (para, byte) = self.para_and_byte_for_utf16(self.utf16_for_source(source));
        let behind = self
            .paragraphs
            .get(para)
            .is_some_and(|p| byte > 0 && byte >= p.len());
        if behind && para + 1 < self.paragraphs.len() {
            return (para + 1, 0);
        }
        (para, byte)
    }

    /// How much is counted up to the end of the first `blocks` blocks.
    pub fn counted_through_blocks(&self, blocks: usize) -> u64 {
        let shown = self.blocks.iter().take(blocks).rev();
        let shown = shown.flat_map(|b| self.leaves_of(b).rev());
        let last = shown.filter_map(paragraph_of).next();
        last.map_or(0, |para| {
            self.counted_before(self.source_for_para_byte(para, usize::MAX))
        })
    }
}

fn paragraph_of(block: &ChapterBlock) -> Option<usize> {
    match block {
        ChapterBlock::Paragraph { para_idx, .. } => Some(*para_idx),
        _ => None,
    }
}

/// Where a page or a slide starts, from the counted characters before it if it
/// starts with a heading and from its first words.
fn start(ch: &ChapterView, heading: Option<u64>, words: Option<(usize, usize)>) -> Option<u32> {
    let heading = heading.map(|counted| ch.source_for_counted(counted));
    let words = words.map(|(para, byte)| ch.source_for_para_byte(para, byte));
    heading.into_iter().chain(words).min()
}

/// Where `page` starts. `None` for one without text.
pub fn page_start(ch: &ChapterView, pages: &[PageSlice], page: usize) -> Option<u32> {
    if page == 0 {
        return Some(0);
    }
    let page = pages.get(page)?;
    let mut heading = None;
    for item in page.leaves() {
        match item {
            PageItem::Paragraph {
                para_idx,
                byte_offset,
                ..
            } => return start(ch, heading, Some((*para_idx, *byte_offset))),
            PageItem::Heading(..) => heading = Some(page.chars_before),
            _ => {}
        }
    }
    start(ch, heading, None)
}

/// [`page_start`] for a slide of the visual novel layout.
pub fn slide_start(ch: &ChapterView, slides: &[VnSlide], slide: usize) -> Option<u32> {
    if slide == 0 {
        return Some(0);
    }
    let slide = slides.get(slide)?;
    let heading = matches!(
        slide.kind,
        VnSlideKind::Text {
            is_heading: true,
            ..
        }
    );
    let words = slide.fragments().first().map(|f| (f.para, f.source_start));
    start(ch, heading.then_some(slide.chars_before), words)
}

/// The place of the page or slide `at` of `count`: a picture is at the text after it.
pub fn from_start(
    ch: &ChapterView,
    at: usize,
    count: usize,
    start: impl Fn(usize) -> Option<u32>,
) -> u32 {
    (at..count).find_map(start).unwrap_or(ch.source_len)
}

/// The page or slide of `count` that shows `source`.
pub fn showing(source: u32, count: usize, start: impl Fn(usize) -> Option<u32>) -> usize {
    let mut all = (0..count).rev();
    all.find(|&i| start(i).is_some_and(|at| at <= source))
        .unwrap_or(0)
}

/// The place of a page from `first` to `next`: `kept` if its words are on it.
pub fn on_page(kept: Option<u32>, first: u32, next: Option<u32>) -> u32 {
    let shown = |at: &u32| *at >= first && next.is_none_or(|next| *at < next);
    kept.filter(shown).unwrap_or(first)
}

/// The paragraphs on the pages of the vertical layout: paragraph, bytes, page.
pub type VerticalParas = [(usize, std::ops::Range<usize>, usize)];

/// The place of a page of the vertical layout.
pub fn vertical(ch: &ChapterView, paras: &VerticalParas, page: usize) -> u32 {
    if page == 0 {
        return 0;
    }
    let first = paras.iter().find(|(.., at)| *at >= page);
    first.map_or(ch.source_len, |(para, bytes, _)| {
        ch.source_for_para_byte(*para, bytes.start)
    })
}

/// How much is counted up to the end of a page of the vertical layout. Only
/// the last page is the end of the chapter.
pub fn vertical_through(ch: &ChapterView, paras: &VerticalParas, page: usize, pages: usize) -> u64 {
    let total = ch.char_count as u64;
    if page + 1 >= pages {
        return total;
    }
    let next = ch.counted_before(vertical(ch, paras, page + 1));
    next.min(total.saturating_sub(1))
}

/// The place of continuous scroll with `block` at the top.
pub fn scroll(ch: &ChapterView, block: usize) -> u32 {
    if block == 0 {
        return 0;
    }
    let first = ch.blocks.iter().skip(block).find_map(paragraph_of);
    first.map_or(ch.source_len, |para| ch.source_for_para_byte(para, 0))
}

/// Where the paragraph after the one at the top begins.
pub fn scroll_next(ch: &ChapterView, block: usize) -> Option<u32> {
    let para = ch.blocks.iter().skip(block).find_map(paragraph_of)? + 1;
    (para < ch.paragraphs.len()).then(|| ch.source_for_para_byte(para, 0))
}

/// The source position that versions until 2026.12.31 made of a place: they
/// took `offset` for a number of counted letters.
pub fn earlier_source(tree: &tree::Chapter, lang: Lang, offset: u64) -> u32 {
    if offset == 0 {
        return 0;
    }
    let letters = tree.chars.iter().zip(0u32..).filter(|&(&c, at)| {
        tree::counted(lang, c)
            && !tree::in_ranges(&tree.uncounted_ranges, at)
            && !tree::in_ranges(&tree.spoiler_ranges, at)
    });
    let at = letters.map(|(_, at)| at).nth(offset as usize);
    at.unwrap_or(tree.chars.len() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{build_epub_chapter_view, load_open_book_blocking, tests::spine_epub};
    use hanstat::reading_stats as rs;
    use hanstat_reading_core::epub::Epub;

    /// Headings, much punctuation, letters outside the BMP, and text that is
    /// not counted.
    fn chinese() -> String {
        let mut text = "<h2>第一章：𠮷野……</h2>".to_owned();
        for i in 0..40 {
            let no = char::from_u32('一' as u32 + i).unwrap();
            text +=
                &format!("<p>“{no}𠮷！”——她说：“……好，好，好。”（{no}）雨，停了。</p><p>……</p>");
            if i % 9 == 4 {
                text += &format!("<h3>节{no}</h3>");
            }
        }
        text
    }

    fn english() -> String {
        let mut text = "<h2>Chapter One: 𝒜 Start</h2>".to_owned();
        for i in 0..40 {
            text += &format!(
                "<p>“Paragraph {i}—don’t,” she said, “… 𝒜 well-known place, number {i}.”</p>"
            );
        }
        text
    }

    /// The first chapter as the desktop has it, and its shared text.
    fn chapter(html: &str, lang: Lang) -> (ChapterView, tree::Chapter) {
        let dir = tempfile::tempdir().unwrap();
        spine_epub(dir.path(), html);
        let path = dir.path().join("novel.epub");
        let epub = Epub::open(&path, Default::default(), Default::default()).unwrap();
        let ch = build_epub_chapter_view(&epub, 0, &epub.spine[0], lang, &mut Default::default());
        let tree = tree::build(&epub, &epub.spine[0], &mut Default::default());
        assert_eq!(ch.counted_to_source.len(), ch.char_count);
        assert_eq!(ch.source_len as usize, tree.chars.len());
        (ch, tree)
    }

    fn both(test: impl Fn(Lang, ChapterView, tree::Chapter)) {
        for (lang, html) in [(Lang::Zh, chinese()), (Lang::En, english())] {
            let (ch, tree) = chapter(&html, lang);
            test(lang, ch, tree)
        }
    }

    /// The shared text at `source` is the text from `byte` of `para`.
    fn assert_shows(tree: &tree::Chapter, source: u32, ch: &ChapterView, para: usize, byte: usize) {
        let shared = tree.chars[source as usize..].iter();
        let shared: String = shared.take_while(|c| **c != '\0').collect();
        assert_eq!(shared, ch.paragraphs[para][byte..], "{para} {byte}");
    }

    #[test]
    fn units_convert_both_ways() {
        both(|_, ch, tree| {
            let mut utf16 = 0;
            for (source, c) in tree.chars.iter().enumerate() {
                assert_eq!(ch.utf16_for_source(source as u32), utf16);
                for half in 0..c.len_utf16() as u32 {
                    assert_eq!(ch.source_for_utf16(utf16 + half), source as u32);
                }
                utf16 += c.len_utf16() as u32;
            }
            for (counted, &source) in ch.counted_to_source.iter().enumerate().skip(1) {
                assert_eq!(ch.source_for_counted(counted as u64), source);
                assert_eq!(ch.counted_before(source), counted as u64);
            }
            for (para, text) in ch.paragraphs.iter().enumerate() {
                let source = ch.source_for_para_byte(para, 0);
                assert_shows(&tree, source, &ch, para, 0);
                assert_eq!(ch.para_and_byte_for_source(source), (para, 0), "{text}");
            }
        })
    }

    #[test]
    fn pages_keep_their_place() {
        both(|lang, ch, tree| {
            let pages =
                crate::reader_state::paginate_chapter(&ch, lang, 380., 260., 19., 1.6, None);
            assert!(pages.len() > 5);
            let start = |page| page_start(&ch, &pages, page);
            for (at, page) in pages.iter().enumerate() {
                let source = from_start(&ch, at, pages.len(), start);
                assert_eq!(showing(source, pages.len(), start), at);
                assert_eq!(ch.counted_before(source), page.chars_before, "page {at}");
                if at > 0
                    && let PageItem::Paragraph {
                        para_idx,
                        byte_offset,
                        ..
                    } = &page.items[0]
                {
                    assert_shows(&tree, source, &ch, *para_idx, *byte_offset);
                }
            }
        })
    }

    #[test]
    fn slides_keep_their_place() {
        both(|lang, ch, tree| {
            let slides = crate::vn::build_vn_slides(&ch, lang, &Default::default());
            assert!(slides.len() > 40);
            let start = |slide| slide_start(&ch, &slides, slide);
            for (at, slide) in slides.iter().enumerate() {
                let source = from_start(&ch, at, slides.len(), start);
                assert_eq!(showing(source, slides.len(), start), at);
                assert_eq!(ch.counted_before(source), slide.chars_before, "slide {at}");
                if let Some(f) = slide.fragments().first()
                    && !slide.is_heading()
                {
                    assert_shows(&tree, source, &ch, f.para, f.source_start);
                }
            }
        })
    }

    #[test]
    fn vertical_pages_keep_their_place() {
        both(|_, ch, tree| {
            // Three pages for each two paragraphs, broken inside the second.
            let mut paras = Vec::new();
            for (para, text) in ch.paragraphs.iter().enumerate() {
                let half = text.char_indices().nth(text.chars().count() / 2).unwrap().0;
                let page = para / 2 * 2;
                if para % 2 == 0 {
                    paras.push((para, 0..text.len(), page));
                } else {
                    paras.push((para, 0..half, page));
                    paras.push((para, half..text.len(), page + 1));
                }
            }
            let pages = paras.last().unwrap().2 + 1;
            let mut before = 0;
            for page in 0..pages {
                let source = vertical(&ch, &paras, page);
                let through = vertical_through(&ch, &paras, page, pages);
                assert!(before <= through && through <= ch.char_count as u64);
                before = through;
                assert_eq!(through == ch.char_count as u64, page + 1 == pages);
                if page == 0 {
                    assert_eq!(source, 0);
                    continue;
                }
                let first = paras.iter().find(|p| p.2 == page).unwrap();
                assert_shows(&tree, source, &ch, first.0, first.1.start);
                assert_eq!(
                    ch.para_and_byte_for_source(source),
                    (first.0, first.1.start)
                );
            }
        })
    }

    #[test]
    fn continuous_scroll_keeps_its_place() {
        both(|lang, ch, tree| {
            assert_eq!(scroll(&ch, 0), 0);
            let mut counted = 0;
            for (block, b) in ch.blocks.iter().enumerate() {
                let text = match b {
                    ChapterBlock::Heading { text, .. } => text,
                    ChapterBlock::Paragraph { para_idx, .. } => {
                        let source = scroll(&ch, block);
                        assert_shows(&tree, source, &ch, *para_idx, 0);
                        assert_eq!(ch.para_and_byte_for_source(source), (*para_idx, 0));
                        assert_eq!(ch.counted_before(source), counted);
                        &ch.paragraphs[*para_idx]
                    }
                    _ => continue,
                };
                counted += crate::reader_state::count_counted_chars(text, lang);
                if paragraph_of(b).is_some() {
                    assert_eq!(ch.counted_through_blocks(block + 1), counted);
                }
            }
            assert_eq!(counted, ch.char_count as u64);
        })
    }

    /// Switching through the layouts ends where it began.
    #[test]
    fn a_place_stays_while_it_is_on_screen() {
        both(|lang, ch, _| {
            let pages =
                crate::reader_state::paginate_chapter(&ch, lang, 380., 260., 19., 1.6, None);
            let slides = crate::vn::build_vn_slides(&ch, lang, &Default::default());
            let page = |at| page_start(&ch, &pages, at);
            let slide = |at| slide_start(&ch, &slides, at);
            for source in (0..ch.source_len).step_by(7) {
                let at = showing(source, pages.len(), page);
                let next = (at + 1..pages.len()).find_map(page);
                assert_eq!(on_page(Some(source), page(at).unwrap(), next), source);
                let at = showing(source, slides.len(), slide);
                let next = (at + 1..slides.len()).find_map(slide);
                assert_eq!(on_page(Some(source), slide(at).unwrap(), next), source);
            }
        });
        assert_eq!(on_page(Some(9), 10, Some(20)), 10);
        assert_eq!(on_page(Some(20), 10, Some(20)), 10);
        assert_eq!(on_page(None, 10, None), 10);
    }

    /// A chapter that is not from an EPUB has places of its own.
    #[test]
    fn a_chapter_without_shared_text_keeps_its_place() {
        let paragraphs = ["“𠮷，好！”", "……", "雨停了。"].map(str::to_owned);
        let mut ch = ChapterView {
            paragraphs: paragraphs.to_vec(),
            loaded: true,
            ..Default::default()
        };
        ch.index_own_text(Lang::Zh);
        assert!(!ch.is_shared());
        for para in 0..3 {
            let source = ch.source_for_para_byte(para, 0);
            assert_eq!(ch.para_and_byte_for_source(source), (para, 0));
        }
        assert_eq!(ch.counted_before(ch.source_for_para_byte(2, 0)), 2);
    }

    /// Versions until 2026.12.31 saved a UTF-16 offset in Scroll and Vertical,
    /// and counted characters in the other layouts, as the same thing.
    #[test]
    fn places_of_earlier_versions_are_understood() {
        let dir = tempfile::tempdir().unwrap();
        let mut open = spine_epub(dir.path(), &chinese());
        let path = dir.path().join("novel.epub");
        let id = "place-of-an-earlier-version";
        open.ensure_chapter_loaded(0);
        let ch = &open.chapters[0];
        let (_, tree) = chapter(&chinese(), Lang::Zh);
        let load = |offset: u64, source: u32, exact: bool| {
            let place = rs::LeftAt {
                offset,
                source: Some(source),
                exact,
                saved: 1_798_000_000,
                ..Default::default()
            };
            rs::update_meta(|s| s.places.insert(id.to_owned(), place));
            let open = load_open_book_blocking(&path, Some(id), None, false)
                .unwrap()
                .0;
            (open.pending_place.unwrap(), open.earlier_place)
        };
        let right = ch.source_for_para_byte(20, 0);
        // Saved in Scroll, in the pages, and on the phone, by an earlier version.
        let utf16 = ch.utf16_for_source(right).into();
        let wrong = earlier_source(&tree, Lang::Zh, utf16);
        assert_ne!(wrong, right);
        assert_eq!(load(utf16, wrong, false).1, Some(right));
        let counted = ch.counted_before(right);
        let page = ch.source_for_counted(counted);
        assert_eq!(load(counted, page, false).0, page);
        assert_eq!(load(right.into(), right, false), (right, None));
        // And by this one.
        assert_eq!(load(counted, right, true), (right, None));

        rs::correct_place(id, counted, Some(right));
        let place = rs::left_at(id).unwrap();
        assert_eq!((place.offset, place.source), (counted, Some(right)));
        assert!(place.exact && place.saved == 1_798_000_000);
        rs::update_meta(|s| s.places.remove(id));
    }
}
