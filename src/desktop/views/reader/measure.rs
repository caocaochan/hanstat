//! What a paragraph on a page is set with, used both to cut a chapter into
//! pages and to draw them, so that a page breaks between the lines shown.

use super::*;
use crate::reader_state::{MeasuredLine, MeasuredPara};
use crate::store::{ChapterView, OpenBook};

/// A chapter longer than this (UTF-8 bytes) is cut into pages by estimate:
/// shaping all of it would hold up the window.
pub(crate) const MEASURED_CHAPTER_BYTES: usize = 600_000;

/// The reader's own settings for the paragraphs of the open book.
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
        h.finish()
    }

    /// The line height of paragraph `idx`, its own or the reader's, in px.
    pub(crate) fn para_line_h(&self, chapter: &ChapterView, idx: usize) -> f32 {
        let own = chapter.layout_of(idx).line_height;
        if own > 0.0 {
            (self.font_size * own.clamp(1.0, 3.0)).max(16.0)
        } else {
            self.line_h
        }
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
        let raw = em * self.font_size + lay.indent_pct * avail_w;
        let left_room = (lay.start_em * self.font_size + lay.start_pct * avail_w).max(0.0);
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
        let spans = css_spans_in_slice(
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
        let set = ParaSet {
            text: SharedString::from(text.clone()),
            font_family: self.font.clone(),
            font_weight: self.weight,
            font_size: px(self.font_size),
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
            only: None,
        };
        let typeset = set.typeset(width, window, cx);
        let mut lines: Vec<MeasuredLine> = Vec::with_capacity(typeset.lines.len());
        for line in &typeset.lines {
            let start = match line.atoms.first() {
                Some(a) => a.byte_range.start,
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
        })
    }
}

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
    /// `text` is the whole paragraph, and only these lines of it are wanted.
    pub(crate) only: Option<OnlyLines>,
}

impl ParaSet {
    pub(crate) fn typeset(
        &self,
        wrap_w: f32,
        window: &mut Window,
        cx: &App,
    ) -> Arc<TypesetParagraph> {
        let mut f = font(self.font_family.clone());
        f.weight = self.font_weight;
        f.fallbacks = Some(typo_fallbacks(self.opts));
        typeset_lines_cached(
            &self.text,
            &self.font_family,
            f,
            self.font_size,
            self.line_height,
            self.only.as_ref().map_or(wrap_w, |o| o.width),
            self.indent,
            self.opts,
            &self.keep,
            &self.spans,
            self.only.as_ref().map(|o| o.lines.clone()),
            window,
            cx,
        )
    }
}
