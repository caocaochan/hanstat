//! A chapter's XHTML as styled blocks and inline runs, ready for layout.
//! Built off the UI thread: nothing here depends on fonts or page size.

use super::css::{Decl, Parser, RuleSet};
use super::epub::{self, Epub};
use super::style::{self, Color32, Display, Len, ListStyle, Style, WhiteSpace};
use crate::lang::Lang;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub type StyleId = u32;

#[derive(Clone, Debug)]
pub struct Img {
    /// ZIP path.
    pub path: String,
    /// `width`/`height` attributes, in CSS px (SVG viewBox units for SVG pages).
    pub attr_w: Option<f32>,
    pub attr_h: Option<f32>,
    /// An image page wrapped in SVG (covers, illustrations): fit to the page.
    pub fit_page: bool,
    /// The link round it, in [`Chapter::links`].
    pub link: Option<u32>,
}

#[derive(Clone, Debug)]
pub enum Inline {
    Text {
        text: String,
        style: StyleId,
        link: Option<u32>,
        /// Index of the first character in [`Chapter::chars`].
        src: u32,
    },
    Image {
        img: Img,
        style: StyleId,
        link: Option<u32>,
    },
    Break,
    /// An element id at this point of the text.
    Anchor(String),
    /// Ruby: the base runs follow until [`Inline::RubyEnd`].
    RubyStart {
        annotation: String,
        style: StyleId,
    },
    RubyEnd,
    /// An inline box (dictionary popups: `inline-block` with a background,
    /// border or padding): its content on one line inside its own box.
    Box {
        items: Vec<Inline>,
        style: StyleId,
        link: Option<u32>,
    },
}

#[derive(Clone, Debug)]
pub enum Child {
    Block(Block),
    Inline(Vec<Inline>),
}

#[derive(Clone, Debug)]
pub struct TableCell {
    pub block: Block,
    pub colspan: u16,
    pub rowspan: u16,
    pub is_header: bool,
}

#[derive(Clone, Debug)]
pub struct TableRow {
    pub cells: Vec<TableCell>,
}

#[derive(Clone, Debug)]
pub struct TableData {
    pub rows: Vec<TableRow>,
}

#[derive(Clone, Debug)]
pub enum BlockKind {
    Flow,
    Image(Img),
    Rule,
    Table(TableData),
}

#[derive(Clone, Debug)]
pub struct Block {
    pub style: StyleId,
    pub kind: BlockKind,
    pub children: Vec<Child>,
    pub id: Option<String>,
    /// A DuChinese sentence translation block, blurred until clicked.
    pub spoiler: Option<u32>,
    /// An HTML heading element (`h1`–`h6`).
    pub heading: bool,
    pub paragraph: bool,
    /// Text shown but left out of every count ([`uncounted`]): reading
    /// stats, chapter lengths, time left.
    pub uncounted: bool,
    /// Per-element `lang` / `xml:lang` attribute when specified on this element.
    pub lang: Option<String>,
    /// EPUB 3 `<aside epub:type="footnote">` / `role="doc-footnote"` that a link of the
    /// same document refers to: hidden from the reading flow and shown as a popup. One
    /// that nothing refers to stays in the text, or it couldn't be read at all.
    pub is_footnote: bool,
    /// List nesting depth (`0` outside lists, `1+` inside `<ul>`/`<ol>`).
    pub list_depth: u8,
}

/// The attribute that marks an element's text as not the book's own (a web
/// novel author's note): shown, but never counted in lengths, reading
/// stats or analysis.
pub const UNCOUNTED_ATTR: &str = "data-yedu-uncounted";

/// `el` carries [`UNCOUNTED_ATTR`].
pub fn uncounted(el: &scraper::node::Element) -> bool {
    el.attr(UNCOUNTED_ATTR).is_some()
}

/// Where a link goes.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkTarget {
    /// A file of the book (ZIP path) and an element id in it; external links
    /// are not kept.
    Chapter {
        path: String,
        fragment: Option<String>,
        /// True for EPUB 3 `epub:type="noteref"` / `role="doc-noteref"` or superscript
        /// footnote references pointing to a fragment anchor.
        footnote: bool,
    },
    /// A dictionary popup's cross-reference: look this up.
    Lookup(String),
    /// A dictionary popup's `<details>` (its number in the document): open
    /// or close it.
    Toggle(u32),
}

pub struct Chapter {
    pub styles: Vec<Style>,
    pub root: Block,
    pub links: Vec<LinkTarget>,
    /// Characters of text, for the book's progress.
    pub text_len: usize,
    /// The letters reading stats count ([`counted`]) in [`Chapter::chars`]:
    /// Chinese characters, or Hangul syllables in a Korean book.
    pub han_len: u32,
    /// Element ids, the characters of text before them and the counted
    /// letters before them (the units of [`Chapter::text_len`] and
    /// [`Chapter::han_len`]).
    pub anchors: Vec<(String, usize, u32)>,
    /// Element IDs in the source-character coordinates of `chars`.
    pub source_anchors: HashMap<String, u32>,
    /// The text in layout order, `'\0'` between blocks and at line breaks:
    /// what a dictionary lookup reads from the character under the pointer.
    pub chars: Vec<char>,
    /// Character ranges in [`Chapter::chars`] belonging to DuChinese sentence
    /// translations (excluded from read-aloud / TTS whether blurred or revealed).
    pub spoiler_ranges: Vec<std::ops::Range<u32>>,
    /// Character ranges in [`Chapter::chars`] of [`Block::uncounted`] blocks,
    /// in order: their letters are never counted ([`Chapter::counts_at`]).
    pub uncounted_ranges: Vec<std::ops::Range<u32>>,
    /// Korean sentence ranges in the original chapter, prepared off the UI thread.
    pub korean_sentences: Option<Vec<std::ops::Range<u32>>>,
    /// The book's language: what [`Chapter::counts`].
    pub lang: Lang,
    /// Inline vector `<svg>` elements keyed by [`inline_svg_key`].
    pub inline_svgs: HashMap<String, String>,
    /// Embedded `@font-face` rules declared by the chapter's stylesheets.
    pub font_faces: Vec<super::css::FontFaceRule>,
}

impl Chapter {
    /// `c` is a letter reading stats count in this chapter ([`counted`]).
    pub fn counts(&self, c: char) -> bool {
        counted(self.lang, c)
    }

    /// `c` at `src` in [`Chapter::chars`] counts: a counted letter outside
    /// the [`Chapter::uncounted_ranges`].
    pub fn counts_at(&self, src: u32, c: char) -> bool {
        self.counts(c) && !in_ranges(&self.uncounted_ranges, src)
    }

    /// Count the reading units of this chapter in its own language
    /// (Han characters, Hangul syllables, kana + kanji, or lexical words),
    /// excluding [`Chapter::uncounted_ranges`].
    pub fn unit_count(&self) -> u32 {
        self.unit_count_for(self.lang)
    }

    /// Count the reading units of this chapter for `lang`, excluding
    /// [`Chapter::uncounted_ranges`].
    pub fn unit_count_for(&self, lang: Lang) -> u32 {
        use crate::lang::CountUnit;
        match lang.spec().count_unit {
            CountUnit::Han | CountUnit::Syllables | CountUnit::KanaKanji => {
                if lang == self.lang {
                    self.han_len
                } else {
                    self.chars
                        .iter()
                        .enumerate()
                        .filter(|&(idx, &c)| {
                            counted(lang, c) && !in_ranges(&self.uncounted_ranges, idx as u32)
                        })
                        .count() as u32
                }
            }
            CountUnit::Words => {
                let mut total = 0usize;
                let mut buf = String::new();
                let flush = |buf: &mut String, total: &mut usize| {
                    if !buf.is_empty() {
                        *total += count_units(lang, buf);
                        buf.clear();
                    }
                };
                let mut pos = 0usize;
                for r in &self.uncounted_ranges {
                    let start = (r.start as usize).min(self.chars.len());
                    let end = (r.end as usize).min(self.chars.len());
                    if pos < start {
                        for &c in &self.chars[pos..start] {
                            if c == '\0' {
                                flush(&mut buf, &mut total);
                            } else {
                                buf.push(c);
                            }
                        }
                        flush(&mut buf, &mut total);
                    }
                    pos = pos.max(end);
                }
                if pos < self.chars.len() {
                    for &c in &self.chars[pos..] {
                        if c == '\0' {
                            flush(&mut buf, &mut total);
                        } else {
                            buf.push(c);
                        }
                    }
                    flush(&mut buf, &mut total);
                }
                total as u32
            }
        }
    }

    /// Convert a legacy desktop text offset to a source position. Its page
    /// count omits collapsed whitespace and synthetic block boundaries.
    pub fn source_for_text_offset(&self, offset: usize) -> u32 {
        if offset == 0 {
            return 0;
        }
        self.chars
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c != '\0' && c != ' ')
            .nth(offset)
            .map_or(self.chars.len(), |(src, _)| src) as u32
    }

    pub fn text_offset_for_source(&self, source: u32) -> Option<usize> {
        Some(
            self.chars
                .get(..source as usize)?
                .iter()
                .filter(|&&c| c != '\0' && c != ' ')
                .count(),
        )
    }

    /// Convert a GPUI desktop counted-character offset (matching [`Chapter::han_len`]
    /// and `PageSlice::chars_before`) to a portable source position.
    pub fn source_for_counted_offset(&self, offset: usize) -> u32 {
        if offset == 0 {
            return 0;
        }
        let counted = self.counted_sources(self.lang);
        let end = self.chars.len() as u32;
        counted.get(offset).copied().unwrap_or(end)
    }

    /// The source position of everything counted for `lang` on the pages of
    /// the chapter, see [`counted_sources`].
    pub fn counted_sources(&self, lang: Lang) -> Vec<u32> {
        counted_sources(lang, &self.chars, |at| {
            in_ranges(&self.uncounted_ranges, at) || in_ranges(&self.spoiler_ranges, at)
        })
    }

    pub fn source_excerpt(&self, source: u32) -> Option<String> {
        let source = source as usize;
        if source > self.chars.len() {
            return None;
        }
        let start = source.saturating_sub(12);
        let end = (source + 48).min(self.chars.len());
        let excerpt: String = self.chars[start..end]
            .iter()
            .map(|&ch| if ch == '\0' || ch == '\n' { ' ' } else { ch })
            .collect();
        Some(excerpt.trim().to_owned())
    }

    /// Where the place is that another device gave as `source`, with `excerpt` from
    /// its [`Self::source_excerpt`]. Versions of the app can leave out different text
    /// (notes, list markers), which moves all places after it: then the nearest
    /// place with that text around it. `None`: the text is not in this chapter.
    pub fn relocate(&self, source: u32, excerpt: &str) -> Option<u32> {
        if self.source_excerpt(source).as_deref() == Some(excerpt) {
            return Some(source);
        }
        let plain = |c: char| !(c.is_whitespace() || c == '\0');
        let wanted: Vec<char> = excerpt.chars().filter(|&c| plain(c)).collect();
        let (at, chars): (Vec<u32>, Vec<char>) = (0u32..)
            .zip(self.chars.iter().copied())
            .filter(|&(_, c)| plain(c))
            .unzip();
        // The text from the place on, then what is before it, then what comes later:
        // the first part of it that is here gives the place.
        let place = excerpt
            .chars()
            .take(12.min(source as usize))
            .filter(|&c| plain(c))
            .count();
        let len = 16.min(wanted.len());
        if len < 6 {
            return None;
        }
        let found = [place, place / 2, 0, place + 12, place + 24]
            .into_iter()
            .filter(|from| from + len <= wanted.len())
            .find_map(|from| {
                let part = &wanted[from..from + len];
                (0..chars.len().saturating_sub(len - 1))
                    .filter(|&i| chars[i..i + len] == *part)
                    .map(|i| at[(i + place).saturating_sub(from).min(at.len() - 1)])
                    .min_by_key(|found| found.abs_diff(source))
            })?;
        // The excerpt does not say how much blank space it lost at its ends: a place
        // close by with the very same one is exact.
        (found.saturating_sub(12)..=found + 12)
            .filter(|&at| self.source_excerpt(at).as_deref() == Some(excerpt))
            .min_by_key(|at| at.abs_diff(found))
            .or(Some(found))
    }
}

/// `at` lies in one of `ranges` (sorted, not overlapping).
pub fn in_ranges(ranges: &[std::ops::Range<u32>], at: u32) -> bool {
    let i = ranges.partition_point(|r| r.end <= at);
    ranges.get(i).is_some_and(|r| r.start <= at)
}

/// A letter reading stats / spoken-sentence filters treat as content:
/// Hangul syllables in Korean, kana + kanji in Japanese, Han characters in
/// Chinese, and alphabetic letters in English/German/French.
pub fn counted(lang: Lang, c: char) -> bool {
    match lang {
        // A modern decomposed syllable starts with a single choseong.
        // Count that source position so read and seek offsets remain valid.
        Lang::Ko => crate::chars::is_hangul_syllable(c) || ('\u{1100}'..='\u{1112}').contains(&c),
        // Kana and kanji (ruby annotations are not counted: see `rt`).
        Lang::Ja => crate::chars::is_kana(c) || crate::chars::is_han(c),
        Lang::Zh => crate::chars::is_han(c),
        l if l.is_latin() => c.is_alphabetic(),
        _ => false,
    }
}

/// Count the reading units of `text` for `lang`: Han characters (Zh),
/// Hangul syllables (Ko), kana + kanji (Ja), or lexical words (En/De/Fr).
pub fn count_units(lang: Lang, text: &str) -> usize {
    use crate::lang::CountUnit;
    use unicode_segmentation::UnicodeSegmentation;
    match lang.spec().count_unit {
        CountUnit::Han | CountUnit::Syllables | CountUnit::KanaKanji => {
            text.chars().filter(|&c| counted(lang, c)).count()
        }
        CountUnit::Words => text
            .unicode_words()
            .filter(|w| w.chars().any(char::is_alphabetic))
            .count(),
    }
}

/// Where each unit that [`count_units`] counts starts in `chars`: a character,
/// or the first letter of a word. Nothing counts where `skip` says so.
pub fn counted_sources(lang: Lang, chars: &[char], skip: impl Fn(u32) -> bool) -> Vec<u32> {
    use crate::lang::CountUnit;
    use unicode_segmentation::UnicodeSegmentation;
    let all = chars.iter().copied().zip(0u32..);
    if lang.spec().count_unit != CountUnit::Words {
        let counts = |&(c, at): &(char, u32)| counted(lang, c) && !skip(at);
        return all.filter(counts).map(|(_, at)| at).collect();
    }
    // Words end at the end of a block, and where the text stops to count.
    let mut out = Vec::new();
    let mut text = String::new();
    let mut start = 0;
    let mut flush = |text: &mut String, start: u32| {
        let (mut bytes, mut at) = (0, start);
        for (byte, word) in text.unicode_word_indices() {
            at += text[bytes..byte].chars().count() as u32;
            bytes = byte;
            if word.chars().any(char::is_alphabetic) {
                out.push(at)
            }
        }
        text.clear()
    };
    for (c, at) in all {
        if c == '\0' || skip(at) {
            flush(&mut text, start);
            continue;
        }
        if text.is_empty() {
            start = at
        }
        text.push(c)
    }
    flush(&mut text, start);
    out
}

/// Style sheets parsed once per book, by the list of sheets a chapter links
/// and the hash of its inline `<style>` blocks.
#[derive(Default)]
pub struct SheetCache {
    cache: HashMap<(Vec<String>, u64), Arc<RuleSet>>,
    ua: Option<Arc<RuleSet>>,
}

/// Rules from a style sheet's text, with no files to import.
pub fn rules(css: &str) -> RuleSet {
    let mut set = RuleSet::default();
    let none = |_: &str| None;
    let mut p = Parser {
        set: &mut set,
        order: 0,
        load: &none,
        seen: Vec::new(),
    };
    p.sheet(css, "");
    set
}

/// The user-agent sheet's rules, parsed once.
pub fn ua_rules() -> Arc<RuleSet> {
    static UA: std::sync::OnceLock<Arc<RuleSet>> = std::sync::OnceLock::new();
    UA.get_or_init(|| Arc::new(rules(style::UA_SHEET))).clone()
}

impl SheetCache {
    fn ua(&mut self) -> Arc<RuleSet> {
        self.ua.get_or_insert_with(ua_rules).clone()
    }

    fn get(&mut self, epub: &Epub, key: Vec<String>, inline: &[(String, String)]) -> Arc<RuleSet> {
        let mut inline_hash = 0u64;
        for (text, base) in inline {
            inline_hash = crate::xxh64::xxh64(text.as_bytes(), inline_hash ^ 0x1);
            inline_hash = crate::xxh64::xxh64(base.as_bytes(), inline_hash ^ 0x2);
        }
        let cache_key = (key, inline_hash);
        if let Some(s) = self.cache.get(&cache_key) {
            return s.clone();
        }
        let mut set = RuleSet::default();
        let load = |p: &str| epub.read_text(p);
        let mut p = Parser {
            set: &mut set,
            order: 0,
            load: &load,
            seen: Vec::new(),
        };
        for path in &cache_key.0 {
            p.sheet_file(path);
        }
        for (text, base) in inline {
            p.sheet(text, base);
        }
        let set = Arc::new(set);
        if self.cache.len() < 64 {
            self.cache.insert(cache_key, set.clone());
        }
        set
    }
}

/// The image path that stands for the `n`th inline `<svg>` of the document `path`.
/// It is unique in the book.
pub fn inline_svg_key(path: &str, n: usize) -> String {
    format!("{INLINE_SVG}{path}/{n}.svg")
}

/// The start of every [`inline_svg_key`].
pub const INLINE_SVG: &str = "__inline_svg__/";

pub fn build(epub: &Epub, path: &str, sheets: &mut SheetCache) -> Chapter {
    let text = epub.read_text(path).unwrap_or_default();
    let doc = scraper::Html::parse_document(&crate::extract::html::expand_self_closing(&text));
    let base = epub::dir_of(path);
    // Linked and embedded sheets, in document order.
    let mut linked = Vec::new();
    let mut inline = Vec::new();
    for e in doc
        .tree
        .root()
        .descendants()
        .filter_map(scraper::ElementRef::wrap)
    {
        match e.value().name() {
            "link" => {
                let rel = e.value().attr("rel").unwrap_or("").to_ascii_lowercase();
                let media_ok = e.value().attr("media").is_none_or(super::css::media_ok);
                if rel.split_whitespace().any(|r| r == "stylesheet")
                    && !rel.contains("alternate")
                    && media_ok
                    && let Some(href) = e.value().attr("href")
                {
                    linked.push(epub::resolve(base, href));
                }
            }
            "style" => inline.push((e.text().collect::<String>(), base.to_owned())),
            _ => {}
        }
    }
    let author = sheets.get(epub, linked, &inline);
    let ua = sheets.ua();
    let (mut chapter, guessed) = build_tree(
        &doc,
        &ua,
        &author,
        Source::Epub {
            base: base.to_owned(),
            path: path.to_owned(),
            duchinese: epub.duchinese,
            lang: epub.lang,
        },
    );
    // A small number that leads to an earlier document is the way back from a note.
    let place = |p: &str| epub.spine.iter().position(|s| s == p);
    for i in guessed {
        if let LinkTarget::Chapter {
            path: to, footnote, ..
        } = &mut chapter.links[i]
            && to != path
            && let Some(there) = place(to)
            && place(path).is_none_or(|here| there < here)
        {
            *footnote = false;
        }
    }
    chapter
}

/// What a document is, for its links and images.
pub enum Source {
    /// A file of the book: links and image paths resolve against it.
    Epub {
        base: String,
        path: String,
        duchinese: bool,
        /// The book's language: what is counted ([`counted`]).
        lang: Lang,
    },
    /// A dictionary popup's entry: `?query=` links look up, `<details>` not in
    /// `open` (numbered in document order) show only their summary, and image
    /// paths are the dictionary's media paths.
    Popup {
        open: std::collections::HashSet<u32>,
        /// Put before image paths (which dictionary's media they are).
        media: String,
        /// The popup's text colour: the document's own, so `currentColor`
        /// (and `color-mix` with it) means it.
        ink: super::style::Color32,
    },
}

/// The styled tree of a parsed document, with `ua` and `author` sheets.
pub fn build_doc(doc: &scraper::Html, ua: &RuleSet, author: &RuleSet, source: Source) -> Chapter {
    build_tree(doc, ua, author, source).0
}

/// Also returns the links that only look like note references
/// ([`LinkOrigin::guessed`]).
fn build_tree(
    doc: &scraper::Html,
    ua: &RuleSet,
    author: &RuleSet,
    source: Source,
) -> (Chapter, Vec<usize>) {
    let mut b = Builder {
        ua,
        author,
        styles: Vec::new(),
        links: Vec::new(),
        link_origins: Vec::new(),
        notes: HashSet::new(),
        source,
        details: 0,
        spoilers: 0,
        summary: None,
        lead: Vec::new(),
        text_len: 0,
        han_seen: 0,
        anchors: Vec::new(),
        cands: Vec::new(),
        root_font: 1.0,
        uncounted: 0,
        list_depth: 0,
        inline_svgs: HashMap::new(),
    };
    let html = doc.root_element();
    let top = match &b.source {
        Source::Popup { ink, .. } => Style {
            color: Some(*ink),
            ..Style::default()
        },
        Source::Epub { .. } => Style::default(),
    };
    let mut root_style = b.compute(&html, &top);
    drop_page_ink(&mut root_style, &b.source);
    b.root_font = root_style.font;
    let root_id = b.push(root_style.clone());
    let mut root = Block {
        style: root_id,
        kind: BlockKind::Flow,
        children: Vec::new(),
        id: None,
        spoiler: None,
        heading: false,
        paragraph: false,
        uncounted: false,
        lang: None,
        is_footnote: false,
        list_depth: 0,
    };
    if let Some(body) = html
        .children()
        .filter_map(scraper::ElementRef::wrap)
        .find(|e| e.value().name() == "body")
    {
        let mut body_style = b.compute(&body, &root_style);
        drop_page_ink(&mut body_style, &b.source);
        let mut block = b.block(&body, body_style);
        // The body's margins are the reader's; a global `body { text-align: left }` reset
        // should not force every normal prose paragraph ragged-left.
        let st = &mut b.styles[block.style as usize];
        st.margin = [Len::Base(0.0); 4];
        st.padding = [Len::Base(0.0); 4];
        st.align_explicit = false;
        block.id = None;
        root.children.push(Child::Block(block));
    }
    if matches!(b.source, Source::Epub { .. }) {
        drop_page_fills(&mut root, &mut b.styles);
    }
    let hidden = settle_notes(&mut root, &mut b);
    let mut chars = Vec::new();
    let mut spoiler_ranges = Vec::new();
    let mut uncounted_ranges = Vec::new();
    let mut source_anchors = HashMap::new();
    index_text(
        &mut root,
        &mut chars,
        Inside::default(),
        &mut spoiler_ranges,
        &mut uncounted_ranges,
        &mut source_anchors,
    );
    let lang = b.lang();
    let han_len = chars
        .iter()
        .enumerate()
        .filter(|&(i, &c)| counted(lang, c) && !in_ranges(&uncounted_ranges, i as u32))
        .count() as u32;
    if hidden {
        // The builder counted the hidden notes too.
        b.text_len = chars.iter().map(|&c| counts(c)).sum();
        for (id, len, han) in &mut b.anchors {
            let Some(&at) = source_anchors.get(id) else {
                continue;
            };
            let before = &chars[..(at as usize).min(chars.len())];
            *len = before.iter().map(|&c| counts(c)).sum();
            *han = before
                .iter()
                .enumerate()
                .filter(|&(i, &c)| counted(lang, c) && !in_ranges(&uncounted_ranges, i as u32))
                .count() as u32;
        }
    }
    let guessed = (0..b.links.len())
        .filter(|&i| b.link_origins.get(i).is_some_and(|o| o.guessed))
        .collect();
    let chapter = Chapter {
        styles: b.styles,
        root,
        links: b.links,
        text_len: b.text_len,
        han_len,
        anchors: b.anchors,
        source_anchors,
        chars,
        spoiler_ranges,
        uncounted_ranges,
        korean_sentences: None,
        lang,
        inline_svgs: b.inline_svgs,
        font_faces: author.font_faces.clone(),
    };
    (chapter, guessed)
}

/// Decide which links are note references and which notes are hidden. A link to
/// a note of the same document is a reference, however it is marked up. Returns
/// whether any note is hidden.
fn settle_notes(root: &mut Block, b: &mut Builder) -> bool {
    /// The links that can be clicked in the text outside the notes.
    fn used(block: &Block, out: &mut HashSet<u32>) {
        if block.is_footnote {
            return;
        }
        if let BlockKind::Image(img) = &block.kind {
            out.extend(img.link);
        }
        each_part(block, &mut |part| match part {
            Part::Block(b) => used(b, out),
            Part::Line(items) => used_inline(items, out),
        });
    }
    fn used_inline(items: &[Inline], out: &mut HashSet<u32>) {
        for item in items {
            match item {
                Inline::Text { text, link, .. } if !text.trim().is_empty() => out.extend(*link),
                Inline::Image { link, .. } => out.extend(*link),
                Inline::Box { items, link, .. } => {
                    out.extend(*link);
                    used_inline(items, out);
                }
                _ => {}
            }
        }
    }
    fn ids(block: &Block, out: &mut HashSet<String>) {
        out.extend(block.id.clone());
        each_part(block, &mut |part| match part {
            Part::Block(b) => ids(b, out),
            Part::Line(items) => out.extend(anchor_ids(items).cloned()),
        });
    }
    /// Shows the notes without a reference. Returns whether any stays hidden.
    fn settle(block: &mut Block, referred: &HashSet<String>) -> bool {
        if block.is_footnote {
            let mut own = HashSet::new();
            ids(block, &mut own);
            block.is_footnote = !own.is_disjoint(referred);
            if block.is_footnote {
                return true;
            }
        }
        let mut hidden = false;
        if let BlockKind::Table(t) = &mut block.kind {
            for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                hidden |= settle(&mut cell.block, referred);
            }
        }
        for child in &mut block.children {
            if let Child::Block(b) = child {
                hidden |= settle(b, referred);
            }
        }
        hidden
    }

    /// The ids in the notes that could be hidden.
    fn note_ids(block: &Block, out: &mut HashSet<String>) {
        if block.is_footnote {
            return ids(block, out);
        }
        each_part(block, &mut |part| {
            if let Part::Block(b) = part {
                note_ids(b, out)
            }
        });
    }

    let Source::Epub { path: own, .. } = &b.source else {
        return false;
    };
    note_ids(root, &mut b.notes);
    let places: HashMap<&str, usize> = b
        .anchors
        .iter()
        .rev()
        .map(|(id, at, _)| (id.as_str(), *at))
        .collect();
    let mut on_page = HashSet::new();
    used(root, &mut on_page);
    let mut referred = HashSet::new();
    for (i, link) in b.links.iter_mut().enumerate() {
        let LinkTarget::Chapter {
            path,
            fragment: Some(id),
            footnote,
        } = link
        else {
            continue;
        };
        if path != own {
            continue;
        }
        let origin = &b.link_origins[i];
        let ahead = places.get(id.as_str()).is_none_or(|&at| at >= origin.at);
        if origin.guessed && !ahead {
            // The way back from a note.
            *footnote = false;
        }
        *footnote |= ahead && b.notes.contains(id);
        if *footnote && on_page.contains(&(i as u32)) {
            referred.insert(id.clone());
        }
    }
    settle(root, &referred)
}

enum Part<'a> {
    Block(&'a Block),
    Line(&'a [Inline]),
}

/// What is straight in `block`, table cells included.
fn each_part(block: &Block, f: &mut dyn FnMut(Part)) {
    if let BlockKind::Table(t) = &block.kind {
        for cell in t.rows.iter().flat_map(|r| &r.cells) {
            f(Part::Block(&cell.block));
        }
    }
    for child in &block.children {
        match child {
            Child::Block(b) => f(Part::Block(b)),
            Child::Inline(items) => f(Part::Line(items)),
        }
    }
}

fn anchor_ids(items: &[Inline]) -> impl Iterator<Item = &String> {
    items.iter().filter_map(|i| match i {
        Inline::Anchor(id) => Some(id),
        _ => None,
    })
}

/// An element marked as a note's text (EPUB 3 structural semantics or DPUB-ARIA).
fn is_note(el: &scraper::node::Element) -> bool {
    el.attrs().any(|(k, v)| {
        let has = |names: &[&str]| v.split_whitespace().any(|t| names.contains(&t));
        (k.contains("type") && has(&["footnote", "rearnote", "endnote"]))
            || (k == "role" && has(&["doc-footnote", "doc-endnote"]))
    })
}

fn luminance(c: Color32) -> f64 {
    crate::theme::relative_luminance(u32::from_be_bytes([0, c.r(), c.g(), c.b()]))
}

/// White, or so close to it that it can only mean the paper.
fn paper_white(c: Color32) -> bool {
    c.r().min(c.g()).min(c.b()) >= 0xf8
}

/// Light text set for a book's own dark page goes with that page
/// ([`drop_page_fills`]): it would vanish on the reader's.
fn drop_page_ink(style: &mut Style, source: &Source) {
    if matches!(source, Source::Epub { .. })
        && style.background.is_some_and(|c| luminance(c) < 0.18)
    {
        style.color = None;
    }
}

/// Take out the fills that are a book's page colour, since the page is the
/// reader's: those of `html` and `body`, paper white, and a light fill under
/// most of the chapter's text (a wrapper round all of it, or one on every
/// paragraph). Drawn, each would be a box round every paragraph. A fill of a
/// block with a border stays with its box, unless it is white.
fn drop_page_fills(root: &mut Block, styles: &mut Vec<Style>) {
    /// The letters over each light fill (`under`: those of the enclosing
    /// blocks, whatever covers them), and all letters.
    fn tally(
        block: &Block,
        styles: &[Style],
        under: &mut Vec<Color32>,
        fills: &mut Vec<(Color32, usize)>,
    ) -> usize {
        let style = &styles[block.style as usize];
        let boxed = style.border.iter().any(|b| b.visible());
        let depth = under.len();
        under.extend(
            style
                .background
                .filter(|&c| !boxed && c.a() > 0 && luminance(c) >= 0.5 && !under.contains(&c)),
        );
        let mut all = 0;
        for child in &block.children {
            match child {
                Child::Block(b) => all += tally(b, styles, under, fills),
                Child::Inline(items) => {
                    let n = letters(items);
                    all += n;
                    for &c in under.iter() {
                        match fills.iter_mut().find(|(f, _)| *f == c) {
                            Some((_, k)) => *k += n,
                            None => fills.push((c, n)),
                        }
                    }
                }
            }
        }
        under.truncate(depth);
        all
    }
    fn letters(items: &[Inline]) -> usize {
        items
            .iter()
            .map(|i| match i {
                Inline::Text { text, .. } => text.chars().filter(|c| !c.is_whitespace()).count(),
                Inline::Box { items, .. } => letters(items),
                _ => 0,
            })
            .sum()
    }
    /// Equal styles share an entry, so a changed one gets its own.
    fn without_fill(id: &mut StyleId, styles: &mut Vec<Style>) {
        let style = Style {
            background: None,
            ..styles[*id as usize].clone()
        };
        if styles.last() != Some(&style) {
            styles.push(style);
        }
        *id = (styles.len() - 1) as StyleId;
    }
    /// `filled`: inside a block whose fill stays, where white is a colour.
    fn clear(block: &mut Block, styles: &mut Vec<Style>, page: &[Color32], filled: bool) {
        let style = &styles[block.style as usize];
        let boxed = style.border.iter().any(|b| b.visible());
        let mut filled = filled;
        if let Some(c) = style.background {
            if !filled && (paper_white(c) || (page.contains(&c) && !boxed)) {
                without_fill(&mut block.style, styles);
            } else {
                filled = true;
            }
        }
        for child in &mut block.children {
            match child {
                Child::Block(b) => clear(b, styles, page, filled),
                Child::Inline(items) if !filled => clear_inline(items, styles, page),
                Child::Inline(_) => {}
            }
        }
    }
    /// Text straight in a block has the block's style, fill included.
    fn clear_inline(items: &mut [Inline], styles: &mut Vec<Style>, page: &[Color32]) {
        for item in items {
            match item {
                Inline::Text { style, .. } => {
                    let fill = styles[*style as usize].background;
                    if fill.is_some_and(|c| paper_white(c) || page.contains(&c)) {
                        without_fill(style, styles);
                    }
                }
                Inline::Box { items, .. } => clear_inline(items, styles, page),
                _ => {}
            }
        }
    }

    without_fill(&mut root.style, styles);
    for child in &mut root.children {
        if let Child::Block(body) = child {
            without_fill(&mut body.style, styles);
        }
    }
    let mut fills = Vec::new();
    let all = tally(root, styles, &mut Vec::new(), &mut fills);
    let page: Vec<Color32> = fills
        .into_iter()
        .filter(|&(_, n)| n > 0 && n * 4 >= all * 3)
        .map(|(c, _)| c)
        .collect();
    clear(root, styles, &page, false);
}

/// Enclosing blocks that mark their text, for [`index_text`].
#[derive(Clone, Copy, Default)]
struct Inside {
    spoiler: bool,
    uncounted: bool,
}

fn record_hidden_anchors(block: &Block, at: u32, source_anchors: &mut HashMap<String, u32>) {
    if let Some(id) = &block.id {
        source_anchors.entry(id.clone()).or_insert(at);
    }
    each_part(block, &mut |part| match part {
        Part::Block(b) => record_hidden_anchors(b, at, source_anchors),
        Part::Line(items) => {
            for id in anchor_ids(items) {
                source_anchors.entry(id.clone()).or_insert(at);
            }
        }
    });
}

/// Number the text runs in layout order and collect their characters, with
/// `'\0'` between blocks and inline groups and at forced breaks.
fn index_text(
    block: &mut Block,
    chars: &mut Vec<char>,
    inside: Inside,
    spoiler_ranges: &mut Vec<std::ops::Range<u32>>,
    uncounted_ranges: &mut Vec<std::ops::Range<u32>>,
    source_anchors: &mut HashMap<String, u32>,
) {
    let here = Inside {
        spoiler: inside.spoiler || block.spoiler.is_some(),
        uncounted: inside.uncounted || block.uncounted,
    };
    let start = chars.len() as u32;
    if let Some(id) = &block.id {
        source_anchors.entry(id.clone()).or_insert(start);
    }
    if block.is_footnote {
        record_hidden_anchors(block, start, source_anchors);
        return;
    }
    if let BlockKind::Table(table) = &mut block.kind {
        for row in &mut table.rows {
            for cell in &mut row.cells {
                index_text(
                    &mut cell.block,
                    chars,
                    here,
                    spoiler_ranges,
                    uncounted_ranges,
                    source_anchors,
                );
                if chars.last().is_some_and(|c| *c != '\0') {
                    chars.push('\0');
                }
            }
        }
    }
    for c in &mut block.children {
        match c {
            Child::Block(b) => index_text(
                b,
                chars,
                here,
                spoiler_ranges,
                uncounted_ranges,
                source_anchors,
            ),
            Child::Inline(items) => {
                let has_text = items
                    .iter()
                    .any(|it| matches!(it, Inline::Text { text, .. } if !text.is_empty()));
                let mut seen_text = false;
                for it in items.iter_mut() {
                    match it {
                        Inline::Text { text, src, .. } => {
                            *src = chars.len() as u32;
                            chars.extend(text.chars());
                            if !text.is_empty() {
                                seen_text = true;
                            }
                        }
                        Inline::Break => {
                            // Keep `<br/>` as a soft line break (`'\n'`) inside the same
                            // paragraph; skip leading breaks before text so paragraph start
                            // offsets stay aligned, while preserving standalone `<p><br/></p>`.
                            if seen_text || !has_text {
                                chars.push('\n');
                            }
                        }
                        Inline::Anchor(id) => {
                            source_anchors
                                .entry(id.clone())
                                .or_insert(chars.len() as u32);
                        }
                        _ => {}
                    }
                }
            }
        }
        if chars.last().is_some_and(|c| *c != '\0') {
            chars.push('\0');
        }
    }
    let end = chars.len() as u32;
    if !inside.spoiler && block.spoiler.is_some() && end > start {
        spoiler_ranges.push(start..end);
    }
    if !inside.uncounted && block.uncounted && end > start {
        uncounted_ranges.push(start..end);
    }
}

/// A table row before its cells are built.
struct PlannedRow<'e> {
    style: Style,
    /// The ids of the row, and of its group if it is the first there.
    ids: Vec<String>,
    cells: Vec<PlannedCell<'e>>,
}

enum PlannedCell<'e> {
    Element(scraper::ElementRef<'e>, Box<Style>),
    /// Content that is in no cell, for one of its own.
    Loose(Vec<ego_tree::NodeRef<'e, scraper::Node>>),
}

/// Where a link is and what it was taken for.
struct LinkOrigin {
    /// The characters of text before it, as in [`Chapter::anchors`].
    at: usize,
    /// Nothing says that it refers to a note; it only looks like it.
    guessed: bool,
}

struct Builder<'a> {
    ua: &'a RuleSet,
    author: &'a RuleSet,
    styles: Vec<Style>,
    links: Vec<LinkTarget>,
    /// One for each of `links`.
    link_origins: Vec<LinkOrigin>,
    /// The ids of the elements that are notes ([`is_note`]).
    notes: HashSet<String>,
    source: Source,
    /// `<details>` elements seen so far (popup documents).
    details: u32,
    /// Spoiler blocks seen so far (DuChinese sentence translations).
    spoilers: u32,
    /// A `<summary>` about to be built: its marker and toggle link.
    summary: Option<(String, u32)>,
    /// A list item's marker for the first line of the block it starts with
    /// (`<li><div>…`), as browsers place it.
    lead: Vec<Inline>,
    text_len: usize,
    /// Counted letters ([`counted`]) in the text so far (for the anchors).
    han_seen: u32,
    anchors: Vec<(String, usize, u32)>,
    cands: Vec<u32>,
    root_font: f32,
    /// [`uncounted`] elements open around the text being built.
    uncounted: u32,
    /// Current `<ul>`/`<ol>` nesting depth.
    list_depth: u8,
    /// Inline vector `<svg>` elements collected from this chapter.
    inline_svgs: HashMap<String, String>,
}

/// Inline content being collected, with CSS white-space processing across
/// element boundaries.
#[derive(Default)]
struct Run {
    items: Vec<Inline>,
    /// A collapsible space is pending (emitted before the next character
    /// unless the line starts or the space is a removable line break).
    pending: Option<(bool, StyleId)>,
    last: Option<char>,
    /// Items at the start that are a list item's marker, nothing else yet.
    marker: usize,
}

impl Run {
    fn has_content(&self) -> bool {
        self.items.iter().any(|i| match i {
            Inline::Text { text, .. } => !text.is_empty(),
            Inline::Image { .. } | Inline::Break | Inline::Box { .. } => true,
            _ => false,
        })
    }

    fn push_char(&mut self, c: char, style: StyleId, link: Option<u32>) {
        if let Some(Inline::Text {
            text,
            style: s,
            link: l,
            ..
        }) = self.items.last_mut()
            && *s == style
            && *l == link
        {
            text.push(c);
        } else {
            self.items.push(Inline::Text {
                text: c.to_string(),
                style,
                link,
                src: 0,
            });
        }
        self.last = Some(c);
    }

    fn text(&mut self, t: &str, style: StyleId, ws: WhiteSpace, link: Option<u32>) -> usize {
        let mut n = 0;
        if !ws.collapses() {
            for c in t.chars() {
                match c {
                    '\n' => {
                        self.items.push(Inline::Break);
                        self.last = None;
                    }
                    '\r' => {}
                    '\t' => {
                        for _ in 0..4 {
                            self.push_char(' ', style, link);
                        }
                    }
                    c => {
                        self.push_char(c, style, link);
                        n += counts(c);
                    }
                }
            }
            return n;
        }
        for c in t.chars() {
            if matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C') {
                if ws == WhiteSpace::PreLine && c == '\n' {
                    self.pending = None;
                    self.items.push(Inline::Break);
                    self.last = None;
                    continue;
                }
                let brk = matches!(c, '\n' | '\r');
                self.pending = Some(match self.pending {
                    Some((b, s)) => (b || brk, s),
                    None => (brk, style),
                });
                continue;
            }
            if let Some((brk, s)) = self.pending.take() {
                // A source line break between two wide characters is removed
                // (CSS Text 3 segment break transformation); a space at the
                // start of a line is dropped.
                let wide_join = brk && self.last.is_some_and(wide) && wide(c);
                if self.last.is_some() && !wide_join {
                    self.push_char(' ', s, link);
                }
            }
            self.push_char(c, style, link);
            n += counts(c);
        }
        n
    }

    fn hard_break(&mut self) {
        self.pending = None;
        self.items.push(Inline::Break);
        self.last = None;
    }

    fn atomic(&mut self, item: Inline) {
        if let Some((_, s)) = self.pending.take()
            && self.last.is_some()
        {
            self.push_char(' ', s, None);
        }
        self.items.push(item);
        self.last = Some('\u{FFFC}');
    }
}

/// The word a dictionary cross-reference looks up: Yomitan's structured
/// content links to `?query=<word>&wildcards=off`.
fn lookup_query(href: &str) -> Option<String> {
    let q = href.strip_prefix('?')?;
    let v = q.split('&').find_map(|kv| kv.strip_prefix("query="))?;
    let v = v.replace('+', " ");
    let s = percent_encoding::percent_decode_str(&v)
        .decode_utf8()
        .ok()?
        .into_owned();
    (!s.is_empty()).then_some(s)
}

/// Whether `c` counts toward a chapter's length: letters (Chinese
/// characters among them) and digits, not punctuation or symbols.
fn counts(c: char) -> usize {
    c.is_alphanumeric() as usize
}

fn wide(c: char) -> bool {
    crate::chars::is_wide(c)
}

impl Builder<'_> {
    /// Adds text node `t`, `n` characters of text once laid out, to the counts.
    fn count(&mut self, t: &str, n: usize) {
        self.text_len += n;
        if self.uncounted > 0 {
            return;
        }
        let lang = self.lang();
        self.han_seen += t.chars().filter(|&c| counted(lang, c)).count() as u32;
    }

    /// The language of the book the document is a chapter of (Chinese for
    /// a dictionary entry).
    fn lang(&self) -> Lang {
        match self.source {
            Source::Epub { lang, .. } => lang,
            _ => Lang::Zh,
        }
    }

    fn push(&mut self, s: Style) -> StyleId {
        // Consecutive equal styles share an entry (siblings mostly repeat).
        if let Some(i) = self.styles.iter().rev().take(8).position(|x| *x == s) {
            return (self.styles.len() - 1 - i) as StyleId;
        }
        self.styles.push(s);
        (self.styles.len() - 1) as StyleId
    }

    fn compute(&mut self, el: &scraper::ElementRef, parent: &Style) -> Style {
        let mut matched: Vec<(bool, u8, u32, u32, &Decl)> = Vec::new();
        let value = el.value();
        let mut cands = std::mem::take(&mut self.cands);
        for (origin, set) in [(0u8, self.ua), (1u8, self.author)] {
            set.candidates(value, &mut cands);
            for &i in &cands {
                let r = &set.rules[i as usize];
                if r.selector.matches(el) {
                    for d in r.decls.iter() {
                        matched.push((d.important, origin, r.specificity, r.order, d));
                    }
                }
            }
        }
        self.cands = cands;
        let inline_decls = value
            .attr("style")
            .map(super::css::parse_declarations)
            .unwrap_or_default();
        for d in &inline_decls {
            matched.push((d.important, 2, u32::MAX, u32::MAX, d));
        }
        // Presentational hints and attributes the reader honours.
        let mut hints = Vec::new();
        if value.attr("hidden").is_some() {
            hints.push(Decl {
                name: "display".into(),
                value: "none".into(),
                important: true,
            });
        }
        if let Some(a) = value.attr("align") {
            hints.push(Decl {
                name: "text-align".into(),
                value: a.to_owned(),
                important: false,
            });
        }
        for d in &hints {
            matched.push((d.important, if d.important { 3 } else { 0 }, 0, 0, d));
        }
        // Normal declarations by origin, specificity and order; then !important.
        matched.sort_by_key(|(imp, origin, spec, order, _)| (*imp, *origin, *spec, *order));
        let decls: Vec<(&Decl, bool)> = matched.iter().map(|m| (m.4, m.1 >= 1)).collect();
        let mut s = parent.inherit();
        let replaced = matches!(value.name(), "img" | "svg" | "image");
        style::apply_with_origin(&mut s, parent, self.root_font, &decls, replaced);
        s
    }

    fn compute_pseudo(
        &self,
        el: &scraper::ElementRef,
        parent: &Style,
        rules: &[super::css::PseudoRule],
    ) -> Option<(Style, Option<String>)> {
        let mut matched: Vec<(bool, u32, u32, &Decl)> = Vec::new();
        for r in rules {
            if r.selector.matches(el) {
                for d in r.decls.iter() {
                    matched.push((d.important, r.specificity, r.order, d));
                }
            }
        }
        if matched.is_empty() {
            return None;
        }
        matched.sort_by_key(|(imp, spec, order, _)| (*imp, *spec, *order));
        let mut content = None;
        let decls: Vec<(&Decl, bool)> = matched
            .iter()
            .map(|m| {
                if m.3.name == "content" {
                    content = super::css::parse_css_content_string(&m.3.value);
                }
                (m.3, true)
            })
            .collect();
        let mut s = parent.inherit();
        style::apply_with_origin(&mut s, parent, self.root_font, &decls, false);
        Some((s, content))
    }

    fn add_link(&mut self, target: LinkTarget, guessed: bool) -> u32 {
        self.links.push(target);
        self.link_origins.push(LinkOrigin {
            at: self.text_len,
            guessed,
        });
        (self.links.len() - 1) as u32
    }

    fn link(&mut self, el: &scraper::ElementRef) -> Option<u32> {
        if el.value().name() != "a" {
            return None;
        }
        let href = el.value().attr("href")?;
        let mut guessed = false;
        let target = match &self.source {
            Source::Epub { base, path, .. } => {
                if href.contains("://") || href.starts_with("mailto:") {
                    return None;
                }
                let frag = epub::fragment(href);
                let path = if href.starts_with('#') {
                    path.clone()
                } else {
                    epub::resolve(base, href)
                };
                let is_noteref_attr = el.value().attrs().any(|(k, v)| {
                    (k.contains("type") && v.split_whitespace().any(|t| t == "noteref"))
                        || (k == "role" && v.split_whitespace().any(|t| t == "doc-noteref"))
                });
                let is_fn_class = el.value().classes().any(|c| {
                    let cl = c.to_ascii_lowercase();
                    cl.contains("footnote") || cl.contains("endnote") || cl.contains("noteref")
                });
                let is_sup = |n: ego_tree::NodeRef<scraper::Node>| {
                    n.value().as_element().is_some_and(|e| e.name() == "sup")
                };
                // `<sup><a>1</a></sup>` and `<a><sup>1</sup></a>` alike.
                let superscript = el.ancestors().take(3).any(is_sup)
                    || (el.children().any(is_sup)
                        && el.children().all(|n| {
                            is_sup(n) || n.value().as_text().is_some_and(|t| t.trim().is_empty())
                        }));
                guessed = !is_noteref_attr && (is_fn_class || superscript);
                let footnote = frag.is_some() && (is_noteref_attr || guessed);
                LinkTarget::Chapter {
                    path,
                    fragment: frag,
                    footnote,
                }
            }
            Source::Popup { .. } => LinkTarget::Lookup(lookup_query(href)?),
        };
        Some(self.add_link(target, guessed))
    }

    /// The block for `el`, whose style is computed.
    fn block(&mut self, el: &scraper::ElementRef, style: Style) -> Block {
        let id = el.value().id().map(str::to_owned);
        if let Some(id) = &id {
            self.anchors
                .push((id.clone(), self.text_len, self.han_seen));
        }
        let is_list_container = matches!(el.value().name(), "ul" | "ol" | "menu" | "dir");
        if is_list_container {
            self.list_depth = self.list_depth.saturating_add(1);
        }
        let list = style.display == Display::ListItem;
        let marker_style = style.list_style;
        let sid = self.push(style.clone());
        let spoiler = if matches!(
            self.source,
            Source::Epub {
                duchinese: true,
                ..
            }
        ) && el.value().name() == "p"
            && el.value().classes().any(|c| c == "tr")
        {
            let n = self.spoilers;
            self.spoilers += 1;
            Some(n)
        } else {
            None
        };
        let heading = matches!(el.value().name(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
        let not_counted = uncounted(el.value());
        let elem_lang = el
            .value()
            .attr("xml:lang")
            .or_else(|| el.value().attr("lang"))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let note = is_note(el.value());
        if let Some(id) = id.as_ref().filter(|_| note) {
            self.notes.insert(id.clone());
        }
        // Until `settle_notes` has seen all links.
        let is_footnote = note && el.value().name() == "aside";
        let mut block = Block {
            style: sid,
            kind: BlockKind::Flow,
            children: Vec::new(),
            id,
            spoiler,
            heading,
            paragraph: el.value().name() == "p",
            uncounted: not_counted,
            lang: elem_lang,
            is_footnote,
            list_depth: self.list_depth,
        };
        self.uncounted += not_counted as u32;
        let mut run = Run::default();
        run.items.append(&mut self.lead);
        let mut link = None;
        if let Some((marker, l)) = self.summary.take() {
            run.items.push(Inline::Text {
                text: marker,
                style: sid,
                link: Some(l),
                src: 0,
            });
            run.last = Some(' ');
            link = Some(l);
        }
        if list && marker_style != ListStyle::None {
            let parent_ol = el
                .parent()
                .and_then(scraper::ElementRef::wrap)
                .filter(|p| p.value().name() == "ol");
            let eff_style = if let Some(ol) = parent_ol {
                match ol.value().attr("type") {
                    Some("a") => ListStyle::LowerAlpha,
                    Some("A") => ListStyle::UpperAlpha,
                    Some("i") => ListStyle::LowerRoman,
                    Some("I") => ListStyle::UpperRoman,
                    Some("1") => ListStyle::Decimal,
                    _ => marker_style,
                }
            } else {
                marker_style
            };
            let start_num = parent_ol
                .and_then(|ol| ol.value().attr("start"))
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(1);
            let idx = el
                .prev_siblings()
                .filter_map(scraper::ElementRef::wrap)
                .filter(|e| e.value().name() == "li")
                .count();
            let marker = format_list_marker(eff_style, start_num + idx);
            run.items.push(Inline::Text {
                text: marker,
                style: sid,
                link: None,
                src: 0,
            });
            run.last = Some(' ');
            run.marker = run.items.len();
        }
        // Static `::before` content (e.g. decorative rules, quotation marks).
        if let Some((before_st, Some(text))) = self.compute_pseudo(el, &style, &self.author.before)
            && !text.is_empty()
        {
            let bsid = self.push(before_st);
            run.text(&text, bsid, style.white_space, link);
        }
        self.children(el, &style, sid, &mut block, &mut run, link);
        // Static `::after` content.
        if let Some((after_st, Some(text))) = self.compute_pseudo(el, &style, &self.author.after)
            && !text.is_empty()
        {
            let asid = self.push(after_st);
            run.text(&text, asid, style.white_space, link);
        }
        self.flush(&mut block, &mut run);
        // Apply `::first-letter` rule to the first typographic letter of this block.
        if let Some((fl_style, _)) = self.compute_pseudo(el, &style, &self.author.first_letter) {
            let fl_sid = self.push(fl_style);
            apply_first_letter(&mut block.children, fl_sid);
        }
        self.uncounted -= not_counted as u32;
        if is_list_container {
            self.list_depth = self.list_depth.saturating_sub(1);
        }
        block
    }

    /// The block for an HTML `<table>` or an element with `display: table`.
    fn table_block(&mut self, el: &scraper::ElementRef, style: Style) -> Block {
        let mut plan = Vec::new();
        self.plan_rows(el, &style, &mut plan);
        // Books place a single block on the page with `display: table`. With
        // nothing side by side it is laid out as any other block is.
        if el.value().name() != "table" && plan.iter().all(|r| r.cells.len() < 2) {
            return self.block(el, style);
        }
        let id = el.value().id().map(str::to_owned);
        if let Some(id) = &id {
            self.anchors
                .push((id.clone(), self.text_len, self.han_seen));
        }
        let sid = self.push(style.clone());
        let mut rows: Vec<TableRow> = plan.into_iter().map(|r| self.table_row(r)).collect();
        fill_row_spans(&mut rows);
        if let Some(caption) = self.table_caption(el, &style, &rows) {
            rows.insert(0, caption);
        }
        Block {
            style: sid,
            kind: BlockKind::Table(TableData { rows }),
            children: Vec::new(),
            id,
            spoiler: None,
            heading: false,
            paragraph: false,
            uncounted: uncounted(el.value()),
            lang: None,
            is_footnote: false,
            list_depth: self.list_depth,
        }
    }

    /// The `<caption>` as a first row over all columns.
    fn table_caption(
        &mut self,
        el: &scraper::ElementRef,
        parent: &Style,
        rows: &[TableRow],
    ) -> Option<TableRow> {
        let caption = el
            .children()
            .filter_map(scraper::ElementRef::wrap)
            .find(|c| c.value().name() == "caption")?;
        let mut style = self.compute(&caption, parent);
        if style.display == Display::None {
            return None;
        }
        if !style.align_explicit {
            style.align = style::Align::Center;
        }
        let columns = rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.colspan).sum::<u16>())
            .max()?;
        let cell = TableCell {
            block: self.block(&caption, style),
            colspan: columns,
            rowspan: 1,
            is_header: false,
        };
        Some(TableRow { cells: vec![cell] })
    }

    /// The rows of a table or row group, nothing in it left out: what is not in
    /// a row gets one (CSS 2.2 §17.2.1, "Generate missing child wrappers").
    fn plan_rows<'e>(
        &mut self,
        el: &scraper::ElementRef<'e>,
        parent: &Style,
        rows: &mut Vec<PlannedRow<'e>>,
    ) {
        /// The row for the content since the last real one.
        fn close<'e>(
            b: &mut Builder,
            loose: &mut Vec<ego_tree::NodeRef<'e, scraper::Node>>,
            parent: &Style,
            rows: &mut Vec<PlannedRow<'e>>,
        ) {
            let style = parent.inherit();
            let cells = b.plan_cells(loose.drain(..), &style);
            if !cells.is_empty() {
                rows.push(PlannedRow {
                    style,
                    ids: Vec::new(),
                    cells,
                });
            }
        }
        let mut loose = Vec::new();
        for node in el.children() {
            let Some(c) = scraper::ElementRef::wrap(node) else {
                loose.push(node);
                continue;
            };
            let name = c.value().name();
            if matches!(name, "colgroup" | "col" | "caption") {
                continue;
            }
            let style = self.compute(&c, parent);
            let ids = c.value().id().map(str::to_owned);
            if style.display == Display::None {
                continue;
            } else if name == "tr" || style.display == Display::TableRow {
                close(self, &mut loose, parent, rows);
                let cells = self.plan_cells(c.children(), &style);
                if !cells.is_empty() {
                    rows.push(PlannedRow {
                        style,
                        ids: ids.into_iter().collect(),
                        cells,
                    });
                }
            } else if matches!(name, "thead" | "tbody" | "tfoot")
                || style.display == Display::TableRowGroup
            {
                close(self, &mut loose, parent, rows);
                let first = rows.len();
                self.plan_rows(&c, &style, rows);
                if let Some(row) = rows.get_mut(first) {
                    row.ids.splice(0..0, ids);
                }
            } else {
                loose.push(node);
            }
        }
        close(self, &mut loose, parent, rows);
    }

    /// The cells of a row. Each run of anything else shares a cell.
    fn plan_cells<'e>(
        &mut self,
        nodes: impl Iterator<Item = ego_tree::NodeRef<'e, scraper::Node>>,
        row: &Style,
    ) -> Vec<PlannedCell<'e>> {
        let mut cells = Vec::new();
        for node in nodes {
            match node.value() {
                // White space between cells is no content.
                scraper::Node::Text(t)
                    if t.trim().is_empty()
                        && !matches!(cells.last(), Some(PlannedCell::Loose(_))) =>
                {
                    continue;
                }
                scraper::Node::Text(_) => {}
                scraper::Node::Element(_) => {
                    let Some(c) = scraper::ElementRef::wrap(node) else {
                        continue;
                    };
                    let style = self.compute(&c, row);
                    if style.display == Display::None {
                        continue;
                    }
                    if matches!(c.value().name(), "td" | "th")
                        || style.display == Display::TableCell
                    {
                        cells.push(PlannedCell::Element(c, Box::new(style)));
                        continue;
                    }
                }
                _ => continue,
            }
            match cells.last_mut() {
                Some(PlannedCell::Loose(run)) => run.push(node),
                _ => cells.push(PlannedCell::Loose(vec![node])),
            }
        }
        cells
    }

    fn table_row(&mut self, row: PlannedRow) -> TableRow {
        let ids: Vec<Inline> = row
            .ids
            .into_iter()
            .map(|id| {
                self.anchors
                    .push((id.clone(), self.text_len, self.han_seen));
                Inline::Anchor(id)
            })
            .collect();
        let mut cells: Vec<TableCell> = row
            .cells
            .into_iter()
            .map(|cell| match cell {
                PlannedCell::Element(el, style) => {
                    let span = |name: &str, most: u16| {
                        el.value()
                            .attr(name)
                            .and_then(|s| s.trim().parse::<u16>().ok())
                            .unwrap_or(1)
                            .clamp(1, most)
                    };
                    TableCell {
                        colspan: span("colspan", 16),
                        rowspan: span("rowspan", 999),
                        is_header: el.value().name() == "th",
                        block: self.block(&el, *style),
                    }
                }
                PlannedCell::Loose(nodes) => TableCell {
                    block: self.anonymous_block(nodes, row.style.inherit()),
                    colspan: 1,
                    rowspan: 1,
                    is_header: false,
                },
            })
            .collect();
        if !ids.is_empty()
            && let Some(first) = cells.first_mut()
        {
            first.block.children.insert(0, Child::Inline(ids));
        }
        TableRow { cells }
    }

    /// A block that no element stands for, round `nodes`.
    fn anonymous_block(
        &mut self,
        nodes: Vec<ego_tree::NodeRef<scraper::Node>>,
        style: Style,
    ) -> Block {
        let sid = self.push(style.clone());
        let mut block = Block {
            style: sid,
            kind: BlockKind::Flow,
            children: Vec::new(),
            id: None,
            spoiler: None,
            heading: false,
            paragraph: false,
            uncounted: false,
            lang: None,
            is_footnote: false,
            list_depth: self.list_depth,
        };
        let mut run = Run::default();
        self.nodes(nodes.into_iter(), &style, sid, &mut block, &mut run, None);
        self.flush(&mut block, &mut run);
        block
    }

    fn flush(&mut self, block: &mut Block, run: &mut Run) {
        if run.has_content() || run.items.iter().any(|i| matches!(i, Inline::Anchor(_))) {
            // Trailing breaks add no empty line.
            while matches!(run.items.last(), Some(Inline::Break)) && run.items.len() > 1 {
                run.items.pop();
            }
            block
                .children
                .push(Child::Inline(std::mem::take(&mut run.items)));
        }
        *run = Run::default();
    }

    fn children(
        &mut self,
        el: &scraper::ElementRef,
        style: &Style,
        sid: StyleId,
        block: &mut Block,
        run: &mut Run,
        link: Option<u32>,
    ) {
        self.nodes(el.children(), style, sid, block, run, link);
    }

    /// `nodes`, children of an element with `style`.
    fn nodes<'e>(
        &mut self,
        nodes: impl Iterator<Item = ego_tree::NodeRef<'e, scraper::Node>>,
        style: &Style,
        sid: StyleId,
        block: &mut Block,
        run: &mut Run,
        link: Option<u32>,
    ) {
        for node in nodes {
            match node.value() {
                scraper::Node::Text(t) => {
                    let n = run.text(t, sid, style.white_space, link);
                    self.count(t, n);
                }
                scraper::Node::Element(_) => {
                    let Some(c) = scraper::ElementRef::wrap(node) else {
                        continue;
                    };
                    self.element(&c, style, block, run, link);
                }
                _ => {}
            }
        }
    }

    fn element(
        &mut self,
        el: &scraper::ElementRef,
        parent: &Style,
        block: &mut Block,
        run: &mut Run,
        link: Option<u32>,
    ) {
        let name = el.value().name();
        let style = self.compute(el, parent);
        if style.display == Display::None {
            return;
        }
        match name {
            "br" => {
                run.hard_break();
                return;
            }
            "img" | "image" => {
                if let Some(mut img) = self.img(el, false) {
                    img.link = link;
                    let block_level =
                        style.display != Display::Inline || style.float != style::Float::None;
                    let sid = self.push(style);
                    if block_level {
                        self.flush(block, run);
                        block.children.push(Child::Block(Block {
                            style: sid,
                            kind: BlockKind::Image(img),
                            children: Vec::new(),
                            id: el.value().id().map(str::to_owned),
                            spoiler: None,
                            heading: false,
                            paragraph: false,
                            uncounted: false,
                            lang: None,
                            is_footnote: false,
                            list_depth: self.list_depth,
                        }));
                    } else {
                        run.atomic(Inline::Image {
                            img,
                            style: sid,
                            link,
                        });
                    }
                }
                return;
            }
            "svg" => {
                let has = |names: &[&str]| {
                    el.descendants()
                        .filter_map(scraper::ElementRef::wrap)
                        .any(|e| names.contains(&e.value().name()))
                };
                let has_vector = has(&[
                    "path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "text",
                ]);
                // An image page: <svg viewBox><image href/></svg>. With anything drawn on
                // the image, the whole is drawn as a vector image.
                if !has_vector
                    && let Some(mut img) = el
                        .descendants()
                        .filter_map(scraper::ElementRef::wrap)
                        .find(|e| e.value().name() == "image")
                        .and_then(|i| self.img(&i, true))
                {
                    img.link = link;
                    let sid = self.push(style);
                    self.flush(block, run);
                    block.children.push(Child::Block(Block {
                        style: sid,
                        kind: BlockKind::Image(img),
                        children: Vec::new(),
                        id: None,
                        spoiler: None,
                        heading: false,
                        paragraph: false,
                        uncounted: false,
                        lang: None,
                        is_footnote: false,
                        list_depth: self.list_depth,
                    }));
                    return;
                }
                // Inline vector SVG (EPUB 3.3 Core Media Type): serialize and rasterize via resvg.
                if has_vector {
                    let path = match &self.source {
                        Source::Epub { path, .. } => path.as_str(),
                        Source::Popup { media, .. } => media.as_str(),
                    };
                    let key = inline_svg_key(path, self.inline_svgs.len());
                    let raw_svg = el.html();
                    self.inline_svgs.insert(key.clone(), raw_svg);
                    let num = |a: &str| {
                        el.value()
                            .attr(a)
                            .and_then(|x| x.trim_end_matches("px").parse::<f32>().ok())
                    };
                    let img = Img {
                        path: key,
                        attr_w: num("width"),
                        attr_h: num("height"),
                        fit_page: has(&["image"]),
                        link,
                    };
                    let block_level = style.display != Display::Inline || img.fit_page;
                    let sid = self.push(style);
                    if block_level {
                        self.flush(block, run);
                        block.children.push(Child::Block(Block {
                            style: sid,
                            kind: BlockKind::Image(img),
                            children: Vec::new(),
                            id: el.value().id().map(str::to_owned),
                            spoiler: None,
                            heading: false,
                            paragraph: false,
                            uncounted: false,
                            lang: None,
                            is_footnote: false,
                            list_depth: self.list_depth,
                        }));
                    } else {
                        run.atomic(Inline::Image {
                            img,
                            style: sid,
                            link,
                        });
                    }
                }
                return;
            }
            "hr" => {
                self.flush(block, run);
                let sid = self.push(style);
                block.children.push(Child::Block(Block {
                    style: sid,
                    kind: BlockKind::Rule,
                    children: Vec::new(),
                    id: None,
                    spoiler: None,
                    heading: false,
                    paragraph: false,
                    uncounted: false,
                    lang: None,
                    is_footnote: false,
                    list_depth: self.list_depth,
                }));
                return;
            }
            "q" => {
                let sid = self.push(style.clone());
                let (open_q, close_q) = if style.quotes_none {
                    ("", "")
                } else {
                    match self.lang() {
                        Lang::Fr => ("«\u{202F}", "\u{202F}»"),
                        Lang::De => ("„", "“"),
                        Lang::Ja => ("「", "」"),
                        Lang::Zh => ("“", "”"),
                        _ => ("“", "”"),
                    }
                };
                if !open_q.is_empty() {
                    run.text(open_q, sid, style.white_space, link);
                }
                self.children(el, &style, sid, block, run, link);
                if !close_q.is_empty() {
                    run.text(close_q, sid, style.white_space, link);
                }
                return;
            }
            "ruby" => {
                // Pairs of base nodes and their reading: `<ruby>小<rt>こ</rt>柳<rt>やなぎ</rt></ruby>`
                // is mono ruby, one reading per base, kept apart so each sits by its
                // own character. A base with no `rt` after it is plain text.
                let mut pairs: Vec<(Vec<ego_tree::NodeRef<'_, scraper::Node>>, String)> =
                    Vec::new();
                let mut base = Vec::new();
                for node in el.children() {
                    match node.value() {
                        scraper::Node::Element(e) if e.name() == "rt" => {
                            let rt: String = scraper::ElementRef::wrap(node)
                                .map(|r| r.text().collect::<String>())
                                .unwrap_or_default()
                                .trim()
                                .to_owned();
                            pairs.push((std::mem::take(&mut base), rt));
                        }
                        scraper::Node::Element(e) if matches!(e.name(), "rp" | "rtc") => {}
                        _ => base.push(node),
                    }
                }
                if !base.is_empty() {
                    pairs.push((base, String::new()));
                }
                let sid = self.push(style.clone());
                let rt_style = {
                    let mut s = style.inherit();
                    s.font = style.font * 0.5;
                    s.weight = 400;
                    self.push(s)
                };
                for (nodes, annotation) in pairs {
                    let has_base = nodes.iter().any(|n| match n.value() {
                        scraper::Node::Text(t) => !t.trim().is_empty(),
                        scraper::Node::Element(_) => true,
                        _ => false,
                    });
                    let ruby = has_base && !annotation.is_empty();
                    if ruby {
                        run.atomic(Inline::RubyStart {
                            annotation,
                            style: rt_style,
                        });
                    }
                    for node in nodes {
                        match node.value() {
                            scraper::Node::Text(t) => {
                                let n = run.text(t, sid, style.white_space, link);
                                self.count(t, n);
                            }
                            scraper::Node::Element(_) => {
                                if let Some(c) = scraper::ElementRef::wrap(node) {
                                    self.element(&c, &style, block, run, link);
                                }
                            }
                            _ => {}
                        }
                    }
                    if ruby {
                        if !matches!(run.items.last(), Some(Inline::RubyStart { .. })) {
                            run.items.push(Inline::RubyEnd);
                        } else {
                            run.items.pop();
                        }
                    }
                }
                return;
            }
            "rt" | "rp" | "rtc" => return,
            "details" if matches!(self.source, Source::Popup { .. }) => {
                self.details(el, style, block, run);
                return;
            }
            _ => {}
        }
        if matches!(self.source, Source::Popup { .. })
            && style.display == Display::Inline
            && style.inline_block
            && (style.background.is_some()
                || style.border.iter().any(|b| b.visible())
                || style
                    .padding
                    .iter()
                    .any(|p| matches!(p, Len::Base(v) if *v > 0.0)))
        {
            let link = self.link(el).or(link);
            let sid = self.push(style.clone());
            let mut inner = Run::default();
            let mut scratch = Block {
                style: sid,
                kind: BlockKind::Flow,
                children: Vec::new(),
                id: None,
                spoiler: None,
                heading: false,
                paragraph: false,
                uncounted: false,
                lang: None,
                is_footnote: false,
                list_depth: self.list_depth,
            };
            self.children(el, &style, sid, &mut scratch, &mut inner, link);
            // Content only; any blocks inside are flattened into the line.
            let mut items = Vec::new();
            for c in scratch.children {
                if let Child::Inline(i) = c {
                    items.extend(i);
                }
            }
            items.extend(inner.items);
            items.retain(|i| !matches!(i, Inline::Break));
            run.atomic(Inline::Box {
                items,
                style: sid,
                link,
            });
            return;
        }
        if name == "table" || style.display == Display::Table {
            self.flush(block, run);
            let tbl = self.table_block(el, style);
            block.children.push(Child::Block(tbl));
            return;
        }
        let is_block = matches!(
            style.display,
            Display::Block
                | Display::ListItem
                | Display::TableRowGroup
                | Display::TableRow
                | Display::TableCell
        );
        if is_block {
            if run.marker > 0 && run.items.len() == run.marker {
                self.lead = std::mem::take(&mut run.items);
                run.last = None;
            }
            run.marker = 0;
            self.flush(block, run);
            let child = self.block(el, style);
            block.children.push(Child::Block(child));
        } else {
            if let Some(id) = el.value().id() {
                self.anchors
                    .push((id.to_owned(), self.text_len, self.han_seen));
                run.items.push(Inline::Anchor(id.to_owned()));
            }
            let link = self.link(el).or(link);
            let sid = self.push(style.clone());
            if let Some((before_st, Some(text))) =
                self.compute_pseudo(el, &style, &self.author.before)
                && !text.is_empty()
            {
                let bsid = self.push(before_st);
                run.text(&text, bsid, style.white_space, link);
            }
            self.children(el, &style, sid, block, run, link);
            if let Some((after_st, Some(text))) =
                self.compute_pseudo(el, &style, &self.author.after)
                && !text.is_empty()
            {
                let asid = self.push(after_st);
                run.text(&text, asid, style.white_space, link);
            }
        }
    }

    /// A popup's `<details>`: its summary, with ▸ (closed) or ▾ (open) as
    /// a link that toggles it; the rest only when open. Open: its `open`
    /// attribute, unless the popup's toggles say otherwise.
    fn details(
        &mut self,
        el: &scraper::ElementRef,
        style: Style,
        block: &mut Block,
        run: &mut Run,
    ) {
        let n = self.details;
        self.details += 1;
        let toggled = match &self.source {
            Source::Popup { open, .. } => open.contains(&n),
            Source::Epub { .. } => false,
        };
        let is_open = (el.value().attr("open").is_some()) != toggled;
        let toggle = self.add_link(LinkTarget::Toggle(n), false);
        self.flush(block, run);
        let sid = self.push(style.clone());
        let mut d = Block {
            style: sid,
            kind: BlockKind::Flow,
            children: Vec::new(),
            id: None,
            spoiler: None,
            heading: false,
            paragraph: false,
            uncounted: false,
            lang: None,
            is_footnote: false,
            list_depth: self.list_depth,
        };
        let mut inner = Run::default();
        let mut has_summary = false;
        for node in el.children() {
            match node.value() {
                scraper::Node::Element(e) if e.name() == "summary" => {
                    let Some(c) = scraper::ElementRef::wrap(node) else {
                        continue;
                    };
                    has_summary = true;
                    self.flush(&mut d, &mut inner);
                    let st = self.compute(&c, &style);
                    self.summary = Some((if is_open { "▾ " } else { "▸ " }.to_owned(), toggle));
                    let b = self.block(&c, st);
                    d.children.push(Child::Block(b));
                }
                _ if !is_open => {}
                scraper::Node::Text(t) => {
                    let n = inner.text(t, sid, style.white_space, None);
                    self.count(t, n);
                }
                scraper::Node::Element(_) => {
                    if let Some(c) = scraper::ElementRef::wrap(node) {
                        self.element(&c, &style, &mut d, &mut inner, None);
                    }
                }
                _ => {}
            }
        }
        if !has_summary {
            // A details without a summary is "Details", as in browsers.
            inner.items.insert(
                0,
                Inline::Text {
                    text: if is_open {
                        "▾ Details"
                    } else {
                        "▸ Details"
                    }
                    .to_owned(),
                    style: sid,
                    link: Some(toggle),
                    src: 0,
                },
            );
        }
        self.flush(&mut d, &mut inner);
        block.children.push(Child::Block(d));
    }

    fn img(&mut self, el: &scraper::ElementRef, fit_page: bool) -> Option<Img> {
        let v = el.value();
        let href = v
            .attr("src")
            .or_else(|| v.attr("xlink:href"))
            .or_else(|| v.attrs().find(|(k, _)| k.ends_with("href")).map(|(_, x)| x))?;
        let path = match &self.source {
            Source::Epub { base, .. } => epub::resolve(base, href),
            Source::Popup { media, .. } => format!("{media}{href}"),
        };
        let num = |a: &str| {
            v.attr(a)
                .and_then(|x| x.trim_end_matches("px").parse::<f32>().ok())
        };
        Some(Img {
            path,
            attr_w: num("width"),
            attr_h: num("height"),
            fit_page,
            link: None,
        })
    }
}

/// Put empty cells where a cell of a row above reaches down (`rowspan`), so that
/// the cells after it stay in their columns.
fn fill_row_spans(rows: &mut [TableRow]) {
    // The cells that reach further: column, rows left, and the cell to put there.
    let mut open: Vec<(u16, u16, TableCell)> = Vec::new();
    for row in rows {
        let above = std::mem::take(&mut open);
        let mut waiting = above.into_iter().peekable();
        let mut cells = Vec::with_capacity(row.cells.len());
        let mut own = std::mem::take(&mut row.cells).into_iter();
        let mut column = 0u16;
        loop {
            let mut spanned = waiting.next_if(|w| w.0 <= column);
            let cell = if spanned.is_none() { own.next() } else { None };
            if spanned.is_none() && cell.is_none() {
                spanned = waiting.next();
            }
            let cell = if let Some((_, left, cell)) = spanned {
                if left > 1 {
                    open.push((column, left - 1, cell.clone()));
                }
                cell
            } else if let Some(cell) = cell {
                if cell.rowspan > 1 {
                    let mut empty = cell.clone();
                    empty.block.children.clear();
                    empty.block.id = None;
                    empty.block.kind = BlockKind::Flow;
                    open.push((column, cell.rowspan - 1, empty));
                }
                cell
            } else {
                break;
            };
            column = column.saturating_add(cell.colspan);
            cells.push(cell);
        }
        row.cells = cells;
    }
}

/// Format an HTML list item marker according to CSS `list-style-type`.
fn format_list_marker(style: ListStyle, n: usize) -> String {
    match style {
        ListStyle::None => String::new(),
        ListStyle::Disc => "• ".to_owned(),
        ListStyle::Circle => "◦ ".to_owned(),
        ListStyle::Square => "▪ ".to_owned(),
        ListStyle::Decimal => format!("{n}. "),
        ListStyle::DecimalLeadingZero => format!("{n:02}. "),
        ListStyle::LowerAlpha => format!("{}. ", to_alpha(n, false)),
        ListStyle::UpperAlpha => format!("{}. ", to_alpha(n, true)),
        ListStyle::LowerRoman => format!("{}. ", to_roman(n, false)),
        ListStyle::UpperRoman => format!("{}. ", to_roman(n, true)),
    }
}

fn to_alpha(mut n: usize, upper: bool) -> String {
    if n == 0 {
        return "0".to_owned();
    }
    let mut chars = Vec::new();
    while n > 0 {
        n -= 1;
        let base = if upper { b'A' } else { b'a' };
        chars.push((base + (n % 26) as u8) as char);
        n /= 26;
    }
    chars.reverse();
    chars.into_iter().collect()
}

fn to_roman(mut n: usize, upper: bool) -> String {
    if n == 0 || n >= 4000 {
        return n.to_string();
    }
    const TABLE: &[(usize, &str)] = &[
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for &(val, sym) in TABLE {
        while n >= val {
            out.push_str(sym);
            n -= val;
        }
    }
    if upper { out } else { out.to_ascii_lowercase() }
}

/// Split the first typographic letter (plus any leading opening quote/bracket per
/// CSS Pseudo-Elements 4) of a block's first text run into its own styled run.
fn apply_first_letter(children: &mut [Child], fl_sid: StyleId) {
    let Some(Child::Inline(items)) = children.first_mut() else {
        return;
    };
    let Some(pos) = items
        .iter()
        .position(|it| matches!(it, Inline::Text { text, .. } if !text.trim().is_empty()))
    else {
        return;
    };
    let Inline::Text {
        text,
        style,
        link,
        src,
    } = &items[pos]
    else {
        return;
    };
    let mut split_at = None;
    let mut saw_letter = false;
    for (idx, ch) in text.char_indices() {
        if !saw_letter {
            if ch.is_whitespace()
                || matches!(
                    ch,
                    '“' | '‘' | '«' | '„' | '"' | '\'' | '(' | '[' | '「' | '『'
                )
            {
                continue;
            }
            saw_letter = true;
            split_at = Some(idx + ch.len_utf8());
        } else {
            break;
        }
    }
    let Some(end) = split_at else {
        return;
    };
    if end >= text.len() {
        if let Inline::Text { style: s, .. } = &mut items[pos] {
            *s = fl_sid;
        }
        return;
    }
    let head = text[..end].to_owned();
    let tail = text[end..].to_owned();
    let orig_style = *style;
    let orig_link = *link;
    let orig_src = *src;
    items[pos] = Inline::Text {
        text: head,
        style: fl_sid,
        link: orig_link,
        src: orig_src,
    };
    items.insert(
        pos + 1,
        Inline::Text {
            text: tail,
            style: orig_style,
            link: orig_link,
            src: orig_src,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn popup_text(html: &str, open: &[u32]) -> (String, Vec<LinkTarget>) {
        let doc = scraper::Html::parse_document(html);
        let ch = build_doc(
            &doc,
            &ua_rules(),
            &RuleSet::default(),
            Source::Popup {
                open: open.iter().copied().collect(),
                media: "d/".into(),
                ink: super::style::Color32::WHITE,
            },
        );
        (ch.chars.iter().filter(|c| **c != '\0').collect(), ch.links)
    }

    /// The fill under each text of a book chapter: its innermost block's,
    /// and the run's own.
    fn fills(css: &str, body: &str) -> Vec<(String, Option<Color32>, Option<Color32>)> {
        let doc = scraper::Html::parse_document(&format!("<html><body>{body}</body></html>"));
        let rules = rules(css);
        let ch = build_doc(
            &doc,
            &ua_rules(),
            &rules,
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                lang: Lang::Zh,
            },
        );
        fn walk(
            b: &Block,
            ch: &Chapter,
            under: Option<Color32>,
            out: &mut Vec<(String, Option<Color32>, Option<Color32>)>,
        ) {
            let under = ch.styles[b.style as usize].background.or(under);
            for c in &b.children {
                match c {
                    Child::Block(b) => walk(b, ch, under, out),
                    Child::Inline(items) => {
                        for i in items {
                            if let Inline::Text { text, style, .. } = i {
                                let own = ch.styles[*style as usize].background;
                                out.push((text.clone(), under, own));
                            }
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(&ch.root, &ch, None, &mut out);
        out
    }

    /// A page colour is no box round every paragraph.
    #[test]
    fn page_fills_are_the_readers() {
        let text = "<h2>第四十五章</h2><p>他沉默了很长时间。</p><p>他不知道自己在想什么。</p>";
        let main = format!("<div class=\"main\">{text}</div>");
        // novel-downloader's sheet, a fill on body, one on each paragraph.
        for (css, body) in [
            (
                "body{background-color:#f0f0f2} div.main{background-color:#fdfdff;border-radius:.5em}",
                main.as_str(),
            ),
            ("body{background:#fff}", text),
            (
                "body,h2{background:transparent} p{background-color:rgba(9,9,9,0)}",
                text,
            ),
            ("html{background:#000} body{background:#222}", text),
            ("div.main{background:#f5f0dc}", &main),
            ("p{background:#f5f0dc}", text),
            ("p,h2{background:white}", text),
            ("div.main{background:#eee} p{background:#fff}", &main),
        ] {
            let got = fills(css, body);
            assert_eq!(got.len(), 3, "{css}");
            for (t, under, own) in &got {
                assert_eq!((under, own), (&None, &None), "{css}: {t}");
            }
        }
    }

    #[test]
    fn boxes_in_the_text_keep_their_fill() {
        let grey = Some(Color32::from_rgb(0xdc, 0xdd, 0xdd));
        let css = ".box{background:#dcdddd} .black{background:#000;color:#fff} .w{background:#fff}
            .frame{background:#f5f0dc;border:1px solid #333}";
        let long = "江面起雾时岸上的声音渐渐远去，渡口就只剩下那盏灯了。";
        let got = fills(
            css,
            &format!(
                "<p>{long}{long}</p><div class=box><p>状态栏</p><p class=w>卡片</p></div><p><span class=w>白</span><span class=black>黑</span></p>"
            ),
        );
        assert_eq!(got[0].1, None);
        assert_eq!(got[1].1, grey);
        assert_eq!(got[2].1, Some(Color32::WHITE), "a white card on grey");
        assert_eq!((got[3].1, got[3].2), (None, None));
        assert_eq!(got[4].2, Some(Color32::BLACK));
        // Whole pages that are a box: a black title page, a framed letter.
        let dark = fills(css, "<div class=black><p>第一卷</p></div>");
        assert_eq!(dark[0].1, Some(Color32::BLACK));
        let frame = fills(css, "<div class=frame><p>见字如面。</p></div>");
        assert!(frame[0].1.is_some());
    }

    /// `<details>`: the summary with ▸ (a toggle link) while closed, the
    /// rest only when open; `open` toggled by the popup's set.
    #[test]
    fn details_open_and_close() {
        let html = "<html><body><details><summary>例</summary><p>正文</p></details><details open><summary>源</summary>出处</details></body></html>";
        let (t, links) = popup_text(html, &[]);
        assert_eq!(t, "▸ 例▾ 源出处");
        assert_eq!(links, [LinkTarget::Toggle(0), LinkTarget::Toggle(1)]);
        let (t, _) = popup_text(html, &[0, 1]);
        assert_eq!(t, "▾ 例正文▸ 源");
    }

    #[test]
    fn cross_references_look_up() {
        let (_, links) = popup_text(
            r#"<html><body><a href="?query=%E8%AF%B4%E8%AF%9D&wildcards=off">说话</a><a href="https://x.org">x</a></body></html>"#,
            &[],
        );
        assert_eq!(links, [LinkTarget::Lookup("说话".into())]);
        assert_eq!(lookup_query("?wildcards=off&query=a+b"), Some("a b".into()));
        assert_eq!(lookup_query("#x"), None);
    }

    /// Popups only: inline boxes with a background become boxes; plain
    /// inline-block stays text, and so does any in a book.
    #[test]
    fn inline_boxes() {
        let doc = scraper::Html::parse_document(
            r#"<html><body><p><span style="display:inline-block;background:#111">简</span><span style="display:inline-block">x</span></p></body></html>"#,
        );
        let boxes = |ch: &Chapter| -> usize {
            fn count(b: &Block) -> usize {
                b.children
                    .iter()
                    .map(|c| match c {
                        Child::Block(b) => count(b),
                        Child::Inline(i) => {
                            i.iter().filter(|x| matches!(x, Inline::Box { .. })).count()
                        }
                    })
                    .sum()
            }
            count(&ch.root)
        };
        let popup = build_doc(
            &doc,
            &ua_rules(),
            &RuleSet::default(),
            Source::Popup {
                open: Default::default(),
                media: String::new(),
                ink: super::style::Color32::WHITE,
            },
        );
        assert_eq!(boxes(&popup), 1);
        let book = build_doc(
            &doc,
            &ua_rules(),
            &RuleSet::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                lang: Lang::Zh,
            },
        );
        assert_eq!(boxes(&book), 0);
    }

    /// Anchors carry the Chinese characters before them, in the unit of
    /// `han_len` (what the contents menu and the bottom bar count): letters,
    /// digits, punctuation and ruby annotations left out.
    #[test]
    fn anchors_count_chinese_characters() {
        let doc = scraper::Html::parse_document(
            r#"<html><body><h1 id="a">第一章 MP3</h1><p>他说：<span id="b">你好</span>2024年</p><p id="c"><ruby>汉<rt>hàn</rt></ruby>字。</p></body></html>"#,
        );
        let ch = build_doc(
            &doc,
            &ua_rules(),
            &RuleSet::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                lang: Lang::Zh,
            },
        );
        let han = |id: &str| ch.anchors.iter().find(|a| a.0 == id).map(|a| a.2);
        assert_eq!(han("a"), Some(0));
        assert_eq!(han("b"), Some(5));
        assert_eq!(han("c"), Some(8));
        assert_eq!(ch.han_len, 10);
        // Letters and digits still count toward the text length.
        assert_eq!(ch.text_len, 17);
    }

    /// Mono ruby (one `rt` per base) stays one pair per base, so each
    /// reading sits by its own character; group ruby stays one pair. The
    /// readings are never counted.
    #[test]
    fn mono_ruby_keeps_each_reading_with_its_base() {
        let doc = scraper::Html::parse_document(
            r#"<html><body><p><ruby>小<rt>こ</rt>柳<rt>やなぎ</rt>奈<rt>な</rt></ruby>さんと<ruby>図書室<rp>（</rp><rt>としょしつ</rt><rp>）</rp></ruby>へ<ruby>行<rt>い</rt>く</ruby></p></body></html>"#,
        );
        let ch = build_doc(
            &doc,
            &ua_rules(),
            &RuleSet::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                lang: Lang::Ja,
            },
        );
        fn walk(b: &Block, out: &mut Vec<(String, String)>) {
            for c in &b.children {
                match c {
                    Child::Block(sub) => walk(sub, out),
                    Child::Inline(items) => {
                        let mut open: Option<(String, String)> = None;
                        for it in items {
                            match it {
                                Inline::RubyStart { annotation, .. } => {
                                    open = Some((String::new(), annotation.clone()));
                                }
                                Inline::RubyEnd => out.extend(open.take()),
                                Inline::Text { text, .. } => {
                                    if let Some((base, _)) = &mut open {
                                        base.push_str(text);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        let mut pairs = Vec::new();
        walk(&ch.root, &mut pairs);
        let pairs: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(b, r)| (b.as_str(), r.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("小", "こ"),
                ("柳", "やなぎ"),
                ("奈", "な"),
                ("図書室", "としょしつ"),
                ("行", "い")
            ]
        );
        // 小柳奈さんと図書室へ行く: readings and rp brackets left out.
        assert_eq!(ch.han_len, 12);
    }

    /// A Korean book counts Hangul syllables, not Chinese characters (a
    /// Han word in it is not read as Chinese); a Chinese book the reverse.
    #[test]
    fn korean_chapters_count_hangul_syllables() {
        let doc = scraper::Html::parse_document(
            r#"<html><body><p>해리 포터와 <span id="a">마법사의 돌</span> 魔法 ㅋㅋ</p></body></html>"#,
        );
        let build = |lang| {
            build_doc(
                &doc,
                &ua_rules(),
                &RuleSet::default(),
                Source::Epub {
                    base: String::new(),
                    path: String::new(),
                    duchinese: false,
                    lang,
                },
            )
        };
        let ko = build(Lang::Ko);
        assert!(ko.lang.is_ko());
        assert_eq!(
            ko.han_len, 10,
            "syllables only: not 魔法, not the jamo ㅋㅋ"
        );
        assert_eq!(ko.anchors.iter().find(|a| a.0 == "a").map(|a| a.2), Some(5));
        assert!(ko.counts('한') && !ko.counts('魔') && !ko.counts('ㅋ'));
        let zh = build(Lang::Zh);
        assert!(zh.lang.is_zh());
        assert_eq!(zh.han_len, 2);

        use unicode_normalization::UnicodeNormalization;
        let decomposed: String = "책을 읽었다".nfd().collect();
        let nfd = scraper::Html::parse_document(&format!("<p>{decomposed}</p>"));
        let nfd = build_doc(
            &nfd,
            &ua_rules(),
            &RuleSet::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                lang: Lang::Ko,
            },
        );
        assert_eq!(nfd.han_len, 5);
        assert!(nfd.chars.contains(&'\u{110e}'));
    }

    #[test]
    fn duchinese_translations_are_spoilers_only_in_duchinese_books() {
        let html = r#"<html><body><p>中文</p><p class="tr" lang="en">English one.</p><p>第二段</p><p class="tr" lang="en">English two.</p></body></html>"#;
        let doc = scraper::Html::parse_document(html);
        let collect = |ch: &Chapter| -> Vec<Option<u32>> {
            fn walk(b: &Block, out: &mut Vec<Option<u32>>) {
                if b.spoiler.is_some() {
                    out.push(b.spoiler);
                }
                for c in &b.children {
                    if let Child::Block(child) = c {
                        walk(child, out);
                    }
                }
            }
            let mut out = Vec::new();
            walk(&ch.root, &mut out);
            out
        };
        let du = build_doc(
            &doc,
            &ua_rules(),
            &RuleSet::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: true,
                lang: Lang::Zh,
            },
        );
        assert_eq!(collect(&du), [Some(0), Some(1)]);
        let other = build_doc(
            &doc,
            &ua_rules(),
            &RuleSet::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                lang: Lang::Zh,
            },
        );
        assert_eq!(collect(&other), []);
    }

    #[test]
    fn counted_offset_round_trips_with_source_offset() {
        let html = "<html><body><p>第一章：你好，世界！</p><p>第二段 ABC 测试。</p></body></html>";
        let doc = scraper::Html::parse_document(html);
        let ch = build_doc(
            &doc,
            &ua_rules(),
            &RuleSet::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                lang: Lang::Zh,
            },
        );
        assert_eq!(ch.han_len, 12);
        assert_eq!(ch.source_for_counted_offset(0), 0);
        let counted = ch.counted_sources(ch.lang);
        assert_eq!(counted.len(), ch.han_len as usize);
        for (offset, &source) in counted.iter().enumerate().skip(1) {
            assert_eq!(ch.source_for_counted_offset(offset), source);
        }
        let end_src = ch.source_for_counted_offset(ch.han_len as usize);
        assert_eq!(end_src as usize, ch.chars.len());
        assert_eq!(ch.unit_count(), ch.han_len);
    }

    #[test]
    fn unit_count_counts_latin_words_and_excludes_uncounted() {
        let html = "<html><body><h2>Chapter 30 -</h2></body></html>";
        let doc = scraper::Html::parse_document(html);
        let ch = build_doc(
            &doc,
            &ua_rules(),
            &RuleSet::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                lang: Lang::Fr,
            },
        );
        // "Chapter" has 7 alphabetic letters, but only 1 lexical word.
        assert_eq!(ch.han_len, 7);
        assert_eq!(ch.unit_count(), 1);

        let dialogue = "<html><body>\
            <h2>Chapter 1 - Enchanté !</h2>\
            <p>Bonjour! Je m'appelle Eddy.</p>\
            <p>Et vous?</p>\
            <div data-yedu-uncounted=\"1\"><p>Ignored author note words</p></div>\
            </body></html>";
        let doc = scraper::Html::parse_document(dialogue);
        let ch = build_doc(
            &doc,
            &ua_rules(),
            &RuleSet::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                lang: Lang::Fr,
            },
        );
        // Chapter(1), Enchanté(2), Bonjour(3), Je(4), m'appelle(5), Eddy(6), Et(7), vous(8).
        assert_eq!(ch.unit_count(), 8);
        assert_eq!(ch.unit_count_for(Lang::En), 8);
        assert_eq!(ch.unit_count_for(Lang::De), 8);
        assert_eq!(ch.unit_count_for(Lang::Es), 8);

        // CJK chapters match `han_len` across Zh, Ko, and Ja.
        for (lang, body) in [
            (Lang::Zh, "<p>你好，世界！</p>"),
            (Lang::Ko, "<p>안녕하세요 세계!</p>"),
            (Lang::Ja, "<p>日本語のテスト。</p>"),
        ] {
            let doc = scraper::Html::parse_document(&format!("<html><body>{body}</body></html>"));
            let cjk = build_doc(
                &doc,
                &ua_rules(),
                &RuleSet::default(),
                Source::Epub {
                    base: String::new(),
                    path: String::new(),
                    duchinese: false,
                    lang,
                },
            );
            assert_eq!(cjk.unit_count(), cjk.han_len);
            assert!(cjk.unit_count() > 0);
        }
    }

    #[test]
    fn a_place_is_found_again_after_text_before_it_changed() {
        let chapter = |body: &str| {
            build_doc(
                &scraper::Html::parse_document(&format!("<html><body>{body}</body></html>")),
                &ua_rules(),
                &RuleSet::default(),
                Source::Epub {
                    base: String::new(),
                    path: String::new(),
                    duchinese: false,
                    lang: Lang::Zh,
                },
            )
        };
        let story = "<p>第二天雨停了，他撑着伞走到渡口，看见船已经开走了。</p><p>老人坐在石头上，慢慢地抽着烟，什么也没有说，只是望着江水。</p><p>天色慢慢暗了下来，对岸的灯一盏一盏地亮起来，他才想起自己一整天都没有吃过东西，于是转身往镇上走去。</p>";
        let old = chapter(&format!(
            "<p>开头有一条很长的注释，新版本不再显示它。</p>{story}"
        ));
        let new = chapter(&format!("<p>开头。</p>{story}"));
        for (at, ch) in old.chars.iter().enumerate() {
            if *ch != '老' && *ch != '伞' && *ch != '抽' {
                continue;
            }
            let excerpt = old.source_excerpt(at as u32).unwrap();
            let found = new.relocate(at as u32, &excerpt).unwrap();
            assert_eq!(new.chars[found as usize], *ch);
            assert_eq!(old.relocate(at as u32, &excerpt), Some(at as u32));
        }
        // The start of a chapter, and text that is not there.
        let start = new.source_excerpt(0).unwrap();
        assert_eq!(new.relocate(3, &start), Some(0));
        assert_eq!(
            new.relocate(5, "这一段文字根本不在这本书的任何地方出现过"),
            None
        );
    }
}
