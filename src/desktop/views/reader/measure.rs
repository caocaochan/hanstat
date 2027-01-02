//! What a paragraph on a page is set with, used both to cut a chapter into
//! pages and to draw them, so that a page breaks between the lines shown.

use super::*;
use crate::reader_state::{CELL_SCALE, MeasuredLine, MeasuredPara};
use crate::store::ParaAlign;
use crate::store::{ChapterView, OpenBook};
use crate::typography::{DropCap, beside_drop_cap};

/// A chapter longer than this (UTF-8 bytes) is cut into pages by estimate:
/// shaping all of it would hold up the window.
pub(crate) const MEASURED_CHAPTER_BYTES: usize = 600_000;

/// The reader's own settings for the paragraphs of the open book.
#[derive(Clone)]
pub(crate) struct ParaSetter {
    pub(crate) font_size: f32,
    pub(crate) line_h: f32,
    pub(crate) font: SharedString,
    pub(crate) weight: FontWeight,
    pub(crate) slot_fonts: [SharedString; 3],
    pub(crate) typo_opts: TypographyOpts,
    show_ruby: bool,
    furigana: FuriganaMode,
    knowledge: Option<Arc<hanstat::anki::Knowledge>>,
    lang: Lang,
    ko_indent: hanstat_reading_core::typeset::KoIndent,
    no_paragraph_indent: bool,
}

impl ParaSetter {
    pub(crate) fn of(app: &YeduApp, open: &OpenBook) -> Self {
        let font_size = app.effective_reader_font_size();
        let trad = open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
        let slot = |slot| {
            SharedString::from(resolve_slot_gpui_font_for_script(
                &app.reader_prefs,
                &app.reader_fonts,
                slot,
                open.lang,
                trad,
            ))
        };
        let subtitles = app.reader_layout == ReaderLayoutMode::VisualNovel
            && app.reader_prefs.vn.style == VnStyle::Afterglow;
        Self {
            font_size,
            line_h: font_size * app.effective_reader_line_height(),
            font: SharedString::from(active_reader_font_for_script(
                &app.reader_prefs,
                &app.reader_fonts,
                open.lang,
                trad,
            )),
            weight: FontWeight(active_reader_weight_for_script(
                &app.reader_prefs,
                &app.reader_fonts,
                open.lang,
                trad,
            ) as f32),
            slot_fonts: [
                slot(ReaderFontSlot::Serif),
                slot(ReaderFontSlot::Sans),
                slot(ReaderFontSlot::Kai),
            ],
            typo_opts: TypographyOpts {
                korean: open.lang.is_ko(),
                squeeze_punct: app.reader_prefs.squeeze_punct,
                latin_gap: app.reader_prefs.latin_gap,
                justify: !subtitles,
                centered: subtitles,
                ko_breaks: app.reader_prefs.ko_breaks,
                end_aligned: false,
                japanese: open.lang.is_ja(),
                traditional: trad,
                latin: open
                    .lang
                    .is_latin()
                    .then_some(hanstat_reading_core::typeset::LatinOpts {
                        lang: open.lang,
                        hyphenate: app.reader_prefs.latin_hyphenation,
                        optical_margins: app.reader_prefs.latin_optical_margins,
                        fr_canadian: false,
                        hyphen_w: 0.0,
                    }),
            },
            show_ruby: app.reader_prefs.show_ruby,
            furigana: app.reader_furigana,
            knowledge: app.knowledge_of(open.lang).cloned(),
            lang: open.lang,
            ko_indent: app.reader_prefs.ko_indent,
            no_paragraph_indent: app.reader_prefs.no_paragraph_indent,
        }
    }

    /// Everything here that moves a line break: pages made with another
    /// value are made again.
    pub(crate) fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.font.hash(&mut h);
        self.slot_fonts.hash(&mut h);
        self.weight.0.to_bits().hash(&mut h);
        self.typo_opts.hash(&mut h);
        self.show_ruby.hash(&mut h);
        (self.furigana as u8).hash(&mut h);
        (self.ko_indent as u8).hash(&mut h);
        self.no_paragraph_indent.hash(&mut h);
        h.finish()
    }

    /// The size of the text of paragraph `idx`, px: smaller in tables.
    pub(crate) fn para_font_size(&self, chapter: &ChapterView, idx: usize) -> f32 {
        if chapter.layout_of(idx).in_cell {
            self.font_size * CELL_SCALE
        } else {
            self.font_size
        }
    }

    /// The line height of paragraph `idx`, its own or the reader's, in px.
    pub(crate) fn para_line_h(&self, chapter: &ChapterView, idx: usize) -> f32 {
        let lay = chapter.layout_of(idx);
        let line_h = if lay.line_height > 0.0 {
            (self.font_size * lay.line_height.clamp(1.0, 3.0)).max(16.0)
        } else if lay.in_cell {
            self.line_h * CELL_SCALE
        } else {
            self.line_h
        };
        // Larger text makes the lines higher, a few words of it only where they'd overlap.
        let len = chapter.paragraphs.get(idx).map_or(0, String::len);
        let initial = self.drop_cap(chapter, idx).map_or(0, |d| d.bytes);
        let larger = chapter
            .css_spans_of(idx)
            .iter()
            .filter(|s| s.scale > 1.0 && s.bytes.end > initial)
            .map(|s| {
                if s.bytes.len() == len {
                    s.scale
                } else {
                    s.scale / 1.3
                }
            })
            .fold(1.0, f32::max);
        line_h * larger
    }

    /// The size of the small picture `picture` in paragraph `idx`, px.
    pub(crate) fn picture_size(
        &self,
        chapter: &ChapterView,
        idx: usize,
        picture: &crate::store::LinePicture,
    ) -> (f32, f32) {
        let em = self.para_font_size(chapter, idx);
        let widest = if chapter.layout_of(idx).in_cell {
            3.0
        } else {
            10.0
        };
        picture.px(em, self.para_line_h(chapter, idx), widest * em, false)
    }

    /// The places of the small pictures in the part of paragraph `idx` that has `len`
    /// bytes from `start`, for [`StyledTextSpan`]s to keep.
    pub(crate) fn picture_spans(
        &self,
        chapter: &ChapterView,
        idx: usize,
        start: usize,
        len: usize,
    ) -> Vec<StyledTextSpan> {
        let ends = chapter
            .paragraphs
            .get(idx)
            .is_some_and(|p| p.len() == start + len);
        let em = self.para_font_size(chapter, idx);
        let pictures = &chapter.layout_of(idx).pictures;
        (pictures.iter().enumerate())
            .filter(|(_, p)| p.at >= start && (p.at < start + len || ends))
            .map(|(k, p)| StyledTextSpan {
                bytes: p.at - start..p.at - start,
                object: Some(self.picture_size(chapter, idx, p).0 + em * PICTURE_PAD * 2.0),
                picture: k,
                opacity: 1.0,
                ..Default::default()
            })
            .collect()
    }

    /// The initial that paragraph `idx` starts with.
    pub(crate) fn drop_cap(&self, chapter: &ChapterView, idx: usize) -> Option<DropCap> {
        let lay = chapter.layout_of(idx);
        let chars = lay.drop_cap_chars as usize;
        if chars == 0 || lay.drop_cap_lines < 2 || lay.align != ParaAlign::Start || lay.in_cell {
            return None;
        }
        let (bytes, _) = chapter.paragraphs.get(idx)?.char_indices().nth(chars)?;
        if lay.pictures.iter().any(|p| p.at < bytes) {
            return None;
        }
        Some(DropCap {
            bytes,
            lines: lay.drop_cap_lines.min(5) as usize,
        })
    }

    /// The first-line indent of paragraph `idx`, px (honoring percentage indents and
    /// clamping negative hanging indents so text never leaves the page box).
    pub(crate) fn indent_for_width(&self, chapter: &ChapterView, idx: usize, avail_w: f32) -> f32 {
        let lay = chapter.layout_of(idx);
        let em = if self.lang.is_ja() {
            chapter.ja_indent_em(idx)
        } else if self.lang.is_ko() {
            chapter.ko_indent_em(idx, self.ko_indent)
        } else if self.lang.is_latin() {
            chapter.latin_indent_em(idx)
        } else if self.lang.is_zh() {
            chapter.zh_indent_em(idx)
        } else {
            0.0
        };
        let size = self.para_font_size(chapter, idx);
        let raw = em * size + lay.indent_pct * avail_w;
        let raw = if self.no_paragraph_indent && raw > 0.0 {
            0.0
        } else {
            raw
        };
        let left_room = (lay.start_em * size + lay.start_pct * avail_w).max(0.0);
        raw.max(-left_room)
    }

    /// The readings over paragraph `idx`, if they are shown.
    pub(crate) fn ruby(&self, chapter: &ChapterView, idx: usize) -> Arc<Vec<RubySpan>> {
        let Some(text) = chapter.paragraphs.get(idx).filter(|_| self.show_ruby) else {
            return Arc::default();
        };
        compute_para_ruby(
            text,
            chapter.ruby_of(idx),
            self.knowledge.as_deref(),
            self.furigana,
            self.lang,
        )
    }

    /// Paragraph `idx` set `width` px wide, its margins off already.
    pub(crate) fn measure(
        &self,
        chapter: &ChapterView,
        idx: usize,
        width: f32,
        window: &mut Window,
        cx: &App,
    ) -> Option<MeasuredPara> {
        let text = chapter.paragraphs.get(idx)?;
        let lay = chapter.layout_of(idx);
        let mut spans = css_spans_in_slice(
            chapter.css_spans_of(idx),
            chapter.links_of(idx),
            0,
            text.len(),
            0,
            false,
            gpui::black(),
            &self.slot_fonts,
        );
        let keep: Arc<[Range<usize>]> = kept_ranges(text, &self.ruby(chapter, idx), &spans).into();
        spans.extend(self.picture_spans(chapter, idx, 0, text.len()));
        let set = ParaSet {
            text: SharedString::from(text.clone()),
            font_family: self.font.clone(),
            font_weight: self.weight,
            font_size: px(self.para_font_size(chapter, idx)),
            line_height: px(self.para_line_h(chapter, idx)),
            indent: self.indent_for_width(chapter, idx, width),
            opts: para_typo_opts(
                self.typo_opts,
                Some(lay.align),
                lay.word_break,
                lay.hyphens,
                lay.justify,
                lay.lang.as_deref(),
            ),
            keep: Arc::clone(&keep),
            spans,
            drop: self.drop_cap(chapter, idx),
            only: None,
        };
        let typeset = set.typeset(width, window, cx);
        let mut lines: Vec<MeasuredLine> = Vec::with_capacity(typeset.lines.len());
        for line in &typeset.lines {
            let start = match line.atoms.first() {
                Some(a) => a.byte_range.start,
                None if !line.pictures.is_empty() => lines.last().map_or(0, |l| l.end),
                // An empty line: only its line break.
                None => lines.last().map_or(0, |l| (l.end + 1).min(text.len())),
            };
            let end = line.atoms.last().map_or(start, |a| a.byte_range.end);
            let hyphen = line.trailing_hyphen.is_some()
                || (self.lang.is_latin() && text[start..end].ends_with(['-', '\u{2010}']));
            lines.push(MeasuredLine { start, end, hyphen });
        }
        Some(MeasuredPara {
            lines,
            line_h: f32::from(set.line_height),
            keep,
            together: set.drop_for(width).map_or(0, |d| d.lines),
        })
    }
}

/// The space on each side of a small picture in the text, em.
pub(crate) const PICTURE_PAD: f32 = 0.05;

/// The lines of a whole paragraph that a page shows.
#[derive(Clone)]
pub(crate) struct OnlyLines {
    pub(crate) lines: Range<usize>,
    /// The width the page was made for, px.
    pub(crate) width: f32,
}

/// A paragraph ready to be typeset at a width.
#[derive(Clone)]
pub(crate) struct ParaSet {
    pub(crate) text: SharedString,
    pub(crate) font_family: SharedString,
    pub(crate) font_weight: FontWeight,
    pub(crate) font_size: Pixels,
    pub(crate) line_height: Pixels,
    pub(crate) indent: f32,
    pub(crate) opts: TypographyOpts,
    pub(crate) keep: Arc<[Range<usize>]>,
    pub(crate) spans: Vec<StyledTextSpan>,
    pub(crate) drop: Option<DropCap>,
    /// `text` is the whole paragraph, and only these lines of it are wanted.
    pub(crate) only: Option<OnlyLines>,
}

impl ParaSet {
    /// The initial, unless the lines are too short for one.
    fn drop_for(&self, width: f32) -> Option<DropCap> {
        self.drop
            .filter(|_| width > f32::from(self.font_size) * 6.0)
    }

    pub(crate) fn typeset(
        &self,
        wrap_w: f32,
        window: &mut Window,
        cx: &App,
    ) -> Arc<TypesetParagraph> {
        let width = self.only.as_ref().map_or(wrap_w, |o| o.width);
        let only = self.only.as_ref().map(|o| o.lines.clone());
        let Some(drop) = self.drop_for(width) else {
            let whole = 0..self.text.len();
            return self.part(whole, width, self.indent, self.font_size, only, window, cx);
        };
        let (fs, lh) = (f32::from(self.font_size), f32::from(self.line_height));
        let ideographic = !self
            .text
            .starts_with(|c: char| c.is_ascii() || c.is_lowercase())
            && self.opts.latin.is_none();
        let size = hanstat_reading_core::typeset::drop_cap(ideographic, drop.lines, lh, fs, 0.0).0;
        let cap = self.part(0..drop.bytes, 1e5, 0.0, px(size), None, window, cx);
        let wide = cap.lines.first().and_then(|l| l.atoms.last());
        let advance = wide.map_or(0.0, |a| a.hit_x + a.hit_w) + fs * 0.25;
        let advance = advance.min(width * 0.45);
        let body = drop.bytes..self.text.len();
        let beside = self.part(body, width - advance, 0.0, self.font_size, None, window, cx);
        let set = beside_drop_cap(
            &cap,
            size / fs,
            drop,
            advance,
            ideographic,
            &beside,
            |from, placed| {
                let below = drop.bytes + from..self.text.len();
                let mut left = self.clone();
                left.spans
                    .retain(|s| !s.bytes.is_empty() || !placed.contains(&s.picture));
                left.part(below, width, 0.0, self.font_size, None, window, cx)
            },
        );
        Arc::new(match only {
            Some(lines) => set.only_lines(lines),
            None => set,
        })
    }

    /// `bytes` of the text set as a paragraph; an initial, larger than the rest, on one line.
    #[allow(clippy::too_many_arguments)]
    fn part(
        &self,
        bytes: Range<usize>,
        width: f32,
        indent: f32,
        size: Pixels,
        lines: Option<Range<usize>>,
        window: &mut Window,
        cx: &App,
    ) -> Arc<TypesetParagraph> {
        let mut f = font(self.font_family.clone());
        f.weight = self.font_weight;
        f.fallbacks = Some(typo_fallbacks(self.opts));
        let mut opts = self.opts;
        let whole = bytes == (0..self.text.len());
        let cut = |r: &Range<usize>| {
            let (start, end) = (r.start.max(bytes.start), r.end.min(bytes.end));
            (start < end).then(|| start - bytes.start..end - bytes.start)
        };
        let (text, keep, spans);
        let (text, keep, spans) = if whole {
            (&self.text, &*self.keep, self.spans.as_slice())
        } else {
            let initial = size != self.font_size;
            if initial {
                opts.justify = false;
            }
            text = SharedString::from(self.text[bytes.clone()].to_owned());
            keep = self.keep.iter().filter_map(cut).collect::<Vec<_>>();
            spans = self
                .spans
                .iter()
                .filter_map(|s| {
                    let at = s.bytes.start;
                    let picture = s.bytes.is_empty() && !initial;
                    Some(StyledTextSpan {
                        bytes: if picture && bytes.start <= at && at <= bytes.end {
                            at - bytes.start..at - bytes.start
                        } else {
                            cut(&s.bytes)?
                        },
                        // The lines it takes give an initial its size.
                        scale: if initial { 0.0 } else { s.scale },
                        valign: if initial { 0 } else { s.valign },
                        ..s.clone()
                    })
                })
                .collect::<Vec<_>>();
            (&text, keep.as_slice(), spans.as_slice())
        };
        typeset_lines_cached(
            text,
            &self.font_family,
            f,
            size,
            self.line_height,
            width,
            indent,
            opts,
            keep,
            spans,
            lines,
            window,
            cx,
        )
    }
}
