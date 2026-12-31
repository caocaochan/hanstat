//! What is on the reader's page or in its scrolling list: headings, paragraphs,
//! images and tables, drawn alike in both.

use super::measure::{OnlyLines, ParaSet, ParaSetter};
use super::*;
use crate::reader_state::BookmarksStore;
use crate::reader_state::{
    CELL_GAP, CELL_PAD, CELL_SCALE, CellFlow, IMAGE_PAD, TableRow, cell_widths,
};
use crate::store::{ChapterView, DecodedImageMap, LinePicture, OpenBook};
use hanstat_reading_core::chapter::{ReaderImage, TextAlign};

/// Everything the blocks of the shown chapter are drawn with.
pub(super) struct Painter {
    pub(super) setter: ParaSetter,
    pub(super) para_gap: f32,
    /// How wide the text is, about, px.
    width: f32,
    /// How high an image may be, px.
    page_h: f32,
    chapters: Arc<Vec<ChapterView>>,
    note: Option<Arc<ChapterView>>,
    images: Arc<DecodedImageMap>,
    ch_idx: usize,
    book_id: String,
    lang: Lang,
    layout: ReaderLayoutMode,
    rth: ReaderTheme,
    entity: Entity<YeduApp>,
    modifier: LookupModifier,
    hover_targets: ReaderModifierLookupTargets,
    lookup: Option<ActiveLookup>,
    selection: Option<ReaderSelection>,
    marked: Option<Arc<hanstat::anki::Knowledge>>,
    highlight_mode: WordHighlightMode,
    highlight_underline: bool,
    highlight_statuses: u8,
    user_names: std::collections::HashSet<String>,
    match_forms: bool,
    search_norm: Arc<Vec<char>>,
    search_raw: SharedString,
    search_hit: Option<(usize, Range<usize>)>,
    search_rects: MatchRects,
    /// The sentence a flashcard came from, when the reader was opened there.
    review_sentence: Option<String>,
    /// The saved passages of this book only.
    bookmarks: BookmarksStore,
    revealed_spoilers: std::collections::HashSet<(usize, usize)>,
    tts_sentence: Option<(usize, Range<usize>)>,
    tts_para: Option<usize>,
}

/// What of it the caller has at hand already.
pub(super) struct Shown<'a> {
    pub(super) setter: ParaSetter,
    pub(super) ch_idx: usize,
    pub(super) width: f32,
    pub(super) page_h: f32,
    pub(super) rth: &'a ReaderTheme,
    pub(super) marked: Option<Arc<hanstat::anki::Knowledge>>,
    pub(super) highlight_mode: WordHighlightMode,
    pub(super) user_names: &'a std::collections::HashSet<String>,
    pub(super) search_norm: Arc<Vec<char>>,
    pub(super) search_raw: SharedString,
    pub(super) search_hit: Option<(usize, Range<usize>)>,
}

impl Painter {
    pub(super) fn new(
        app: &YeduApp,
        open: &OpenBook,
        shown: Shown,
        entity: Entity<YeduApp>,
    ) -> Self {
        let font_size = shown.setter.font_size;
        let passages = app.bookmarks.passages.get_key_value(&open.id);
        let returned = app.review.return_to.as_ref().filter(|r| {
            r.book_id == open.id && r.chapter == shown.ch_idx && !r.sentence.trim().is_empty()
        });
        Self {
            para_gap: resolved_paragraph_gap(font_size, app.reader_prefs.paragraph_spacing),
            setter: shown.setter,
            width: shown.width,
            page_h: shown.page_h,
            chapters: Arc::clone(&open.chapters),
            note: None,
            images: Arc::clone(&open.images),
            ch_idx: shown.ch_idx,
            book_id: open.id.clone(),
            lang: open.lang,
            layout: app.reader_layout,
            rth: *shown.rth,
            entity,
            modifier: app.dict_engine.modifier,
            hover_targets: app.reader_hover_targets.clone(),
            lookup: app.active_lookup.clone(),
            selection: app.reader_selection.clone(),
            marked: shown.marked,
            highlight_mode: shown.highlight_mode,
            highlight_underline: app.reader_prefs.highlight_underline,
            highlight_statuses: app.reader_prefs.highlight_statuses,
            user_names: shown.user_names.clone(),
            match_forms: app.store.known.match_word_forms,
            search_norm: shown.search_norm,
            search_raw: shown.search_raw,
            search_hit: shown.search_hit,
            search_rects: Rc::clone(&app.reader_search_rects),
            review_sentence: returned.map(|r| r.sentence.trim().to_owned()),
            bookmarks: BookmarksStore {
                passages: passages
                    .map(|(id, list)| (id.clone(), list.clone()))
                    .into_iter()
                    .collect(),
                ..Default::default()
            },
            revealed_spoilers: app.reader_revealed_spoilers.clone(),
            tts_sentence: app.tts.current_sentence(),
            tts_para: app.tts.current_para(),
        }
    }

    /// The painter for the text of a note card `width` wide.
    pub(super) fn of_note(
        app: &YeduApp,
        open: &OpenBook,
        rth: &ReaderTheme,
        note: Arc<ChapterView>,
        width: f32,
        entity: Entity<YeduApp>,
    ) -> Self {
        let mut setter = ParaSetter::of(app, open);
        setter.font_size *= 0.9;
        setter.line_h *= 0.9;
        let shown = Shown {
            setter,
            ch_idx: NOTE_CHAPTER,
            width,
            page_h: 320.0,
            rth,
            marked: app.knowledge_of(open.lang).cloned(),
            highlight_mode: app.reader_word_highlights,
            user_names: &app.reader_names(open.lang),
            search_norm: Arc::default(),
            search_raw: SharedString::default(),
            search_hit: None,
        };
        Self {
            note: Some(note),
            para_gap: 6.0,
            layout: ReaderLayoutMode::SinglePage,
            bookmarks: BookmarksStore::default(),
            tts_sentence: None,
            tts_para: None,
            ..Self::new(app, open, shown, entity)
        }
    }

    fn chapter(&self) -> &ChapterView {
        self.note
            .as_deref()
            .unwrap_or_else(|| &self.chapters[self.ch_idx])
    }

    pub(super) fn paragraph(
        &self,
        idx: usize,
        text: &str,
        byte_offset: usize,
        indent: bool,
        on_page: Option<&PageLines>,
    ) -> ReaderParagraph {
        let Self { setter, rth, .. } = self;
        let ParaSetter {
            font: reader_font,
            weight: reader_weight,
            slot_fonts,
            typo_opts,
            ..
        } = setter;
        let (reader_weight, typo_opts) = (*reader_weight, *typo_opts);
        let chapter = self.chapter();
        let font_size = setter.para_font_size(chapter, idx);
        let rendered = SharedString::from(text.to_owned());
        let lay = chapter.layout_of(idx);
        let box_w = on_page.map_or(self.width, |p| p.width);
        let first_line_indent = if indent {
            setter.indent_for_width(chapter, idx, box_w)
        } else {
            0.0
        };
        // A page can end inside a word, so words, matches and sentences are looked for in the
        // whole paragraph and then cut to the part of it on this page.
        let on_slice = |r: &Range<usize>| range_in_slice(r, byte_offset, rendered.len());
        let shown_para = chapter
            .paragraphs
            .get(idx)
            .filter(|p| p.get(byte_offset..byte_offset + text.len()) == Some(text));
        let highlights: Vec<Range<usize>> = self
            .lookup
            .as_ref()
            .filter(|a| a.chapter_idx == self.ch_idx && a.para_idx == idx)
            .map(|a| {
                a.highlight_byte_ranges
                    .iter()
                    .filter_map(on_slice)
                    .collect()
            })
            .unwrap_or_default();
        let search_ranges = if self.search_norm.is_empty() {
            Vec::new()
        } else {
            let find = |t: &str| {
                find_search_byte_ranges_for_lang(t, &self.search_raw, &self.search_norm, self.lang)
            };
            match shown_para {
                Some(whole) => find(whole).iter().filter_map(on_slice).collect(),
                None => find(text),
            }
        };
        let review_sent_range = self.review_sentence.as_ref().and_then(|r| {
            let needle = r.as_str();
            let find = |t: &str| {
                t.find(needle).map(|s| s..s + needle.len()).or_else(|| {
                    let short: String = needle.chars().take(18).collect();
                    (!short.is_empty())
                        .then(|| t.find(&short).map(|s| s..s + short.len()))
                        .flatten()
                })
            };
            match shown_para {
                Some(whole) => find(whole).as_ref().and_then(on_slice),
                None => find(text),
            }
        });
        let search_active_range = self
            .search_hit
            .as_ref()
            .filter(|(p, _)| *p == idx)
            .and_then(|(_, r)| {
                let slice_end = byte_offset + rendered.len();
                if r.end <= byte_offset || r.start >= slice_end {
                    return None;
                }
                let rel_s = r.start.saturating_sub(byte_offset);
                let rel_e = r.end.min(slice_end).saturating_sub(byte_offset);
                (rel_s < rel_e
                    && rendered.is_char_boundary(rel_s)
                    && rendered.is_char_boundary(rel_e))
                .then_some(rel_s..rel_e)
            })
            .or(review_sent_range);
        let selection_range = self
            .selection
            .as_ref()
            .filter(|s| {
                s.chapter_idx == self.ch_idx && s.para_idx == idx && s.text_start == byte_offset
            })
            .map(ReaderSelection::byte_range)
            .filter(|r| r.start < r.end);
        let word_marks = if let Some(k) = &self.marked {
            let (whole, start) = chapter.whole_text(idx, byte_offset, text);
            let marks = compute_word_marks(
                whole,
                k,
                &self.user_names,
                self.highlight_mode,
                self.lang,
                self.match_forms,
            );
            marks_in_slice(marks, byte_offset - start, text.len())
        } else {
            Arc::new(Vec::new())
        };
        let highlight_audio = self.layout != ReaderLayoutMode::VisualNovel;
        let tts_sent_range = self.tts_sentence.clone().and_then(|(p, r)| {
            if !highlight_audio || p != idx {
                return None;
            }
            let slice_end = byte_offset + rendered.len();
            if r.end <= byte_offset || r.start >= slice_end {
                return None;
            }
            let rel_s = r.start.saturating_sub(byte_offset);
            let rel_e = r.end.min(slice_end).saturating_sub(byte_offset);
            (rel_s < rel_e && rendered.is_char_boundary(rel_s) && rendered.is_char_boundary(rel_e))
                .then_some(rel_s..rel_e)
        });
        let tts_bg = if highlight_audio && tts_sent_range.is_none() && self.tts_para == Some(idx) {
            Some(with_alpha(hex(rth.cyan), 0.20))
        } else {
            None
        };

        let rendered_len = rendered.len();
        let para_ink = lay
            .block_color
            .map(|c| book_text_hsla(c, rth.page, rth.dark))
            .unwrap_or_else(|| rth.ink());
        let mut css_spans = css_spans_in_slice(
            chapter.css_spans_of(idx),
            chapter.links_of(idx),
            byte_offset,
            rendered_len,
            rth.page,
            rth.dark,
            rth.accent(),
            slot_fonts,
        );
        css_spans.extend(setter.picture_spans(chapter, idx, byte_offset, rendered_len));
        let pictures = (lay.pictures.iter())
            .map(|p| LineImage {
                size: setter.picture_size(chapter, idx, p),
                image: self.shown_image(&p.image.path, Some(&p.image)),
                at: p.at.saturating_sub(byte_offset),
                link: p.image.link.clone(),
            })
            .collect();
        let links_in_slice: Vec<ParaLink> = chapter
            .links_of(idx)
            .iter()
            .filter_map(|lk| {
                let s = lk.bytes.start.max(byte_offset);
                let e = lk.bytes.end.min(byte_offset + rendered_len);
                (s < e).then(|| ParaLink {
                    bytes: s - byte_offset..e - byte_offset,
                    spine: lk.spine,
                    fragment: lk.fragment.clone(),
                    footnote: lk.footnote,
                })
            })
            .collect();
        let saved_ranges: Vec<(String, Range<usize>)> = self
            .bookmarks
            .saved_passage_byte_ranges_for_para(&self.book_id, self.ch_idx, chapter, idx)
            .into_iter()
            .filter_map(|(id, r)| {
                let s = r.start.max(byte_offset);
                let e = r.end.min(byte_offset + rendered_len);
                (s < e).then(|| (id, s - byte_offset..e - byte_offset))
            })
            .collect();
        let para_line_h = setter.para_line_h(chapter, idx);
        let para_opts = para_typo_opts(
            typo_opts,
            Some(lay.align),
            lay.word_break,
            lay.hyphens,
            lay.justify,
            lay.lang.as_deref(),
        );
        // A part of the paragraph keeps the lines the whole of it has.
        let whole = on_page.and_then(|p| {
            let all = chapter.paragraphs.get(idx)?;
            Some(ParaSet {
                text: SharedString::from(all.clone()),
                font_family: reader_font.clone(),
                font_weight: reader_weight,
                font_size: px(font_size),
                line_height: px(para_line_h),
                indent: setter.indent_for_width(chapter, idx, p.width),
                opts: para_opts,
                keep: Arc::clone(&p.keep),
                drop: setter.drop_cap(chapter, idx),
                spans: {
                    let mut spans = css_spans_in_slice(
                        chapter.css_spans_of(idx),
                        chapter.links_of(idx),
                        0,
                        all.len(),
                        rth.page,
                        rth.dark,
                        rth.accent(),
                        slot_fonts,
                    );
                    spans.extend(setter.picture_spans(chapter, idx, 0, all.len()));
                    spans
                },
                only: Some(OnlyLines {
                    lines: p.lines.clone(),
                    width: p.width,
                }),
            })
        });
        let block_bg = lay.block_bg.map(|c| {
            let mut h = book_fill_hsla(c, rth.dark);
            if let Some(op) = lay.block_opacity {
                h.a *= op;
            }
            h
        });
        let block_border = (lay.block_border_width_em > 0.0).then(|| {
            let bc = lay
                .block_border_color
                .map(|c| book_fill_hsla(c, rth.dark))
                .unwrap_or_else(|| rth.border());
            (bc, (lay.block_border_width_em * font_size).clamp(1.0, 4.0))
        });
        let block_radius = (lay.block_radius_em * font_size).clamp(0.0, 14.0);
        let box_join_top =
            lay.box_id > 0 && idx > 0 && chapter.layout_of(idx - 1).box_id == lay.box_id;
        let box_join_bottom = lay.box_id > 0
            && idx + 1 < chapter.paragraphs.len()
            && chapter.layout_of(idx + 1).box_id == lay.box_id;
        ReaderParagraph {
            entity: self.entity.clone(),
            book_id: self.book_id.clone(),
            chapter_idx: self.ch_idx,
            para_idx: idx,
            byte_offset,
            text: rendered,
            font_family: reader_font.clone(),
            font_weight: reader_weight,
            font_size: px(font_size),
            line_height: px(para_line_h),
            first_line_indent,
            typo_opts: para_opts,
            drop: setter
                .drop_cap(chapter, idx)
                .filter(|_| byte_offset == 0 && self.layout != ReaderLayoutMode::VisualNovel),
            whole,
            margin_start: lay.start_em * font_size,
            margin_end: lay.end_em * font_size,
            margin_start_pct: lay.start_pct,
            margin_end_pct: lay.end_pct,
            pad_top: lay.pad_top * font_size,
            pad_bottom: lay.pad_bottom * font_size,
            quote: lay.quote,
            side_borders: [
                lay.border_top > 0.0,
                lay.border_right > 0.0,
                lay.border_bottom > 0.0,
                lay.border_left > 0.0,
            ],
            links: links_in_slice,
            saved_ranges,
            saved_bg: with_alpha(hex(rth.yellow), if rth.dark { 0.22 } else { 0.28 }),
            accent_color: rth.accent(),
            border_color: rth.border(),
            ink: para_ink,
            page_rgb: rth.page,
            dark_theme: rth.dark,
            css_spans,
            pictures,
            block_bg,
            block_border,
            block_radius,
            box_join_top,
            box_join_bottom,
            join_above: 0.0,
            secondary_ink: rth.muted(),
            highlight_bg: with_alpha(hex(rth.yellow), if rth.dark { 0.30 } else { 0.38 }),
            search_bg: with_alpha(hex(rth.yellow), if rth.dark { 0.26 } else { 0.36 }),
            search_active_bg: with_alpha(hex(rth.orange), if rth.dark { 0.44 } else { 0.46 }),
            search_active_border: hex(rth.orange),
            search_ranges,
            search_active_range,
            search_rects: Rc::clone(&self.search_rects),
            selection_bg: with_alpha(rth.accent(), if rth.dark { 0.34 } else { 0.26 }),
            selection_range,
            tts_sent_bg: with_alpha(hex(rth.cyan), if rth.dark { 0.28 } else { 0.24 }),
            tts_sent_range,
            word_colors: [
                hex(rth.words[0]),
                hex(rth.words[1]),
                hex(rth.words[2]),
                hex(rth.words[3]),
                hex(rth.words[4]),
            ],
            highlight_underline: self.highlight_underline,
            highlight_by_anki: self.highlight_mode == WordHighlightMode::ByAnkiStatus,
            highlight_statuses: self.highlight_statuses,
            tts_bg,
            highlights,
            word_marks,
            ruby: ruby_in_slice(&setter.ruby(chapter, idx), byte_offset, rendered_len),
            emphasis: emphasis_in_slice(chapter.emphasis_of(idx), byte_offset, rendered_len),
            emphasis_under: self.lang.is_zh(),
            modifier: self.modifier,
            hover_targets: self.hover_targets.clone(),
            reveal_bytes: None,
        }
    }

    /// A block of the scrolling list, the gap below it included.
    pub(super) fn block(&self, id: usize) -> AnyElement {
        let chapter = self.chapter();
        let block = &chapter.blocks[id];
        let para = |at: usize| match chapter.blocks.get(at) {
            Some(ChapterBlock::Paragraph { para_idx, .. }) => Some(*para_idx),
            _ => None,
        };
        let after = id > 0 && para(id).is_some_and(|p| p > 0 && para(id - 1) == Some(p - 1));
        let font_size = self.setter.font_size;
        let below = |em: f32, pct: f32| {
            if id == 0 {
                return 0.0;
            }
            let book = (em * font_size)
                .max(pct * self.width)
                .min(self.page_h * 0.4);
            (book - self.para_gap).max(0.0)
        };
        let item = match block {
            ChapterBlock::Rule => PageItem::Rule,
            ChapterBlock::Heading {
                text,
                start_em,
                align,
                pictures,
                ..
            } => {
                let own = self.lang.is_ja() || self.lang.is_latin();
                let start = if own && *align == ParaAlign::Start {
                    start_em * font_size
                } else {
                    0.0
                };
                PageItem::Heading(text.clone(), start, *align, pictures.clone())
            }
            ChapterBlock::Image { meta, .. } => {
                let space = meta
                    .as_ref()
                    .map_or(0.0, |m| below(m.space_before, m.space_before_pct));
                self.flow().image_item(block, self.width, space)
            }
            ChapterBlock::Table(table) => match self.flow().table(*table, self.width) {
                Some(PageItem::Table {
                    table_idx,
                    rows,
                    widths,
                    ..
                }) => {
                    let of = &chapter.tables[table_idx];
                    PageItem::Table {
                        table_idx,
                        rows,
                        widths,
                        space_before: below(of.space_before, of.space_before_pct),
                    }
                }
                _ => return div().into_any_element(),
            },
            ChapterBlock::Paragraph {
                para_idx,
                uncounted,
                spoiler,
            } => {
                let lay = chapter.layout_of(*para_idx);
                PageItem::Paragraph {
                    text: chapter
                        .paragraphs
                        .get(*para_idx)
                        .cloned()
                        .unwrap_or_default(),
                    para_idx: *para_idx,
                    byte_offset: 0,
                    indent: true,
                    uncounted: *uncounted,
                    spoiler: *spoiler,
                    space_before: below(lay.space_before, lay.space_before_pct),
                    on_page: None,
                }
            }
        };
        div()
            .w_full()
            .pb(px(self.para_gap))
            .child(self.item(id, &item, after))
            .into_any_element()
    }

    fn flow(&self) -> CellFlow<'_> {
        CellFlow {
            chapter: self.chapter(),
            lang: self.lang,
            font_size: self.setter.font_size,
            line_h: self.setter.line_h,
            page_h: self.page_h,
        }
    }

    /// The image at `path` in the colours of the theme, if it is decoded.
    fn shown_image(
        &self,
        path: &str,
        meta: Option<&ReaderImage>,
    ) -> Option<Arc<gpui::RenderImage>> {
        let (image, ..) = self.images.get(path)?;
        Some(if self.rth.dark && meta.is_some_and(|m| m.filter_invert) {
            inverted(image)
        } else {
            Arc::clone(image)
        })
    }

    /// The text of a heading with the small `pictures` in it.
    fn heading_line(&self, text: &str, align: ParaAlign, pictures: &[LinePicture]) -> AnyElement {
        if pictures.is_empty() {
            return text.to_owned().into_any_element();
        }
        let em = self.setter.font_size + 3.0;
        let mut line = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(em * 0.1));
        line = match align {
            ParaAlign::Start => line,
            ParaAlign::Center => line.justify_center(),
            ParaAlign::End => line.justify_end(),
        };
        let mut from = 0;
        for p in pictures {
            if let Some(before) = text.get(from..p.at).filter(|t| !t.is_empty()) {
                line = line.child(before.to_owned());
                from = p.at;
            }
            let (w, h) = p.px(em, em * 1.5, em * 10.0, false);
            let image = self.shown_image(&p.image.path, Some(&p.image));
            line = line.child(
                div()
                    .flex_none()
                    .w(px(w))
                    .h(px(h))
                    .children(image.map(|i| img(i).size_full().object_fit(ObjectFit::Contain))),
            );
        }
        line.children(text.get(from..).map(str::to_owned))
            .into_any_element()
    }

    fn image(
        &self,
        id: usize,
        path: &str,
        (w, h): (f32, f32),
        meta: Option<&ReaderImage>,
        space_before: f32,
    ) -> AnyElement {
        let mut shown = div().id(("reader-image", id)).flex_none().w(px(w)).h(px(h));
        if let Some(image) = self.shown_image(path, meta) {
            shown = shown.child(img(image).size_full().object_fit(ObjectFit::Contain));
        }
        if let Some(link) = meta.and_then(|m| m.link.clone()) {
            let entity = self.entity.clone();
            shown = shown
                .cursor(CursorStyle::PointingHand)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    entity.update(cx, |app, cx| {
                        let fragment = link.fragment.as_deref();
                        app.follow_epub_link(link.spine as usize, fragment, link.footnote, cx)
                    })
                });
        }
        let (start, end) =
            crate::reader_state::image_insets(meta, self.width, self.setter.font_size);
        div()
            .w_full()
            .mt(px(space_before))
            .pl(px(start))
            .pr(px(end))
            .py(px(IMAGE_PAD))
            .flex()
            .map(|d| match meta.map(|m| m.align) {
                Some(TextAlign::Start) => d.justify_start(),
                Some(TextAlign::End) => d.justify_end(),
                _ => d.justify_center(),
            })
            .child(shown)
            .into_any_element()
    }

    fn table(
        &self,
        id: usize,
        table_idx: usize,
        rows: &[TableRow],
        widths: &[f32],
        space_before: f32,
    ) -> AnyElement {
        let rth = &self.rth;
        let Some(table) = self.chapter().tables.get(table_idx) else {
            return div().into_any_element();
        };
        let line = with_alpha(rth.border(), 0.75);
        let header = with_alpha(rth.muted(), if rth.dark { 0.14 } else { 0.08 });
        let (start, _) =
            crate::reader_state::table_insets(table, self.width, self.setter.font_size);
        let mut out = div()
            .ml(px(start))
            .mt(px(space_before + 4.0))
            .mb(px(4.0))
            .w(px(widths.iter().sum()))
            .flex_none()
            .rounded(px(4.0))
            .border_1()
            .border_color(line)
            .overflow_hidden()
            .flex()
            .flex_col();
        for (at, row) in rows.iter().enumerate() {
            let Some(of) = table.rows.get(row.row) else {
                continue;
            };
            let mut shown = div()
                .w_full()
                .flex()
                .min_h(px(self.setter.line_h * CELL_SCALE + 2.0 * CELL_PAD.1))
                .when(at > 0, |d| d.border_t_1().border_color(line))
                .when(of.is_header(), |d| d.bg(header));
            let cell_w = cell_widths(table, row.row, widths);
            for (ci, ((cell, of), w)) in row.cells.iter().zip(&of.cells).zip(cell_w).enumerate() {
                let fill = of.background.map(|c| {
                    argb_to_hsla(hanstat_reading_core::theme::book_fill_argb(c, rth.dark))
                });
                shown = shown.child(
                    div()
                        .w(px(w))
                        .flex_none()
                        .px(px(CELL_PAD.0))
                        .py(px(CELL_PAD.1))
                        .flex()
                        .flex_col()
                        .gap(px(CELL_GAP))
                        .when(ci > 0, |d| d.border_l_1().border_color(line))
                        .when_some(fill, |d, c| d.bg(c))
                        .children(cell.iter().enumerate().map(|(k, item)| {
                            self.item(
                                ((id * 512 + at) * 64 + ci) * 64 + k + (1 << 40),
                                item,
                                false,
                            )
                        })),
                );
            }
            out = out.child(shown);
        }
        out.into_any_element()
    }

    /// `id`: different for all that is shown at once.
    /// `after`: right below the paragraph before it, whose box it may go on with.
    pub(super) fn item(&self, id: usize, item: &PageItem, after: bool) -> AnyElement {
        let Self { setter, rth, .. } = self;
        let (font_size, reader_font) = (setter.font_size, &setter.font);
        let chapter = self.chapter();
        match item {
            PageItem::ChapterTitle(title) => div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(rth.border())
                .font_family(reader_font.clone())
                .text_size(px(font_size + 4.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rth.text())
                .child(title.clone())
                .into_any_element(),
            PageItem::Heading(text, start, align, pictures) => div()
                .w_full()
                .when(*align == crate::store::ParaAlign::Start, |d| {
                    d.pl(px(*start))
                })
                .when(*align == crate::store::ParaAlign::Center, |d| {
                    d.text_center()
                })
                .when(*align == crate::store::ParaAlign::End, |d| d.text_right())
                .pt(px(6.0))
                .pb(px(2.0))
                .font_family(reader_font.clone())
                .text_size(px(font_size + 3.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rth.text())
                .child(self.heading_line(text, *align, pictures))
                .into_any_element(),
            PageItem::Rule => div()
                .w_full()
                .py(px(6.0))
                .flex()
                .justify_center()
                .child(div().w(px(140.0)).h(px(1.0)).bg(rth.border()))
                .into_any_element(),
            PageItem::Image {
                path,
                size,
                meta,
                space_before,
            } => self.image(id, path, *size, meta.as_deref(), *space_before),
            PageItem::Table {
                table_idx,
                rows,
                widths,
                space_before,
            } => self.table(id, *table_idx, rows, widths, *space_before),
            PageItem::Paragraph {
                text,
                para_idx,
                byte_offset,
                indent,
                uncounted,
                spoiler,
                space_before,
                on_page,
            } => {
                let p_idx = *para_idx;
                if *spoiler {
                    let revealed = self.revealed_spoilers.contains(&(self.ch_idx, p_idx));
                    let trans_size = (font_size * 0.80).clamp(13.5, 19.5);
                    return render_spoiler_translation(
                        ("spoiler-blk", id),
                        text,
                        revealed,
                        trans_size,
                        self.lang,
                        false,
                        self.ch_idx,
                        p_idx,
                        rth,
                        self.entity.clone(),
                    )
                    .into_any_element();
                }
                let mut el = self.paragraph(p_idx, text, *byte_offset, *indent, on_page.as_ref());
                if after && el.box_join_top {
                    el.join_above = self.para_gap + space_before;
                }
                // All of the note card is a note.
                let uncounted = &(*uncounted && self.ch_idx != NOTE_CHAPTER);
                let lay = chapter.layout_of(p_idx);
                let uncounted_bar = *uncounted && !lay.quote && lay.border_left <= 0.0;
                if uncounted_bar {
                    div()
                        .w_full()
                        .mt(px(*space_before))
                        .when(lay.block_opacity.is_none(), |d| d.opacity(0.68))
                        .pl(px(10.0))
                        .border_l_2()
                        .border_color(rth.border())
                        .child(el)
                        .into_any_element()
                } else if *uncounted && lay.block_opacity.is_none() {
                    div()
                        .w_full()
                        .mt(px(*space_before))
                        .opacity(0.68)
                        .child(el)
                        .into_any_element()
                } else if *space_before > 0.0 {
                    div()
                        .w_full()
                        .mt(px(*space_before))
                        .child(el)
                        .into_any_element()
                } else {
                    el.into_any_element()
                }
            }
        }
    }
}

/// `image` with its colours turned round, for line art on a dark page.
pub(super) fn inverted(image: &Arc<gpui::RenderImage>) -> Arc<gpui::RenderImage> {
    thread_local! {
        static MADE: std::cell::RefCell<Vec<(gpui::ImageId, Arc<gpui::RenderImage>)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    MADE.with_borrow_mut(|made| {
        if let Some((_, hit)) = made.iter().find(|(id, _)| *id == image.id) {
            return Arc::clone(hit);
        }
        let (Some(bytes), size) = (image.as_bytes(0), image.size(0)) else {
            return Arc::clone(image);
        };
        let mut bytes = bytes.to_vec();
        for p in bytes.as_chunks_mut::<4>().0 {
            p[..3].iter_mut().for_each(|c| *c = 255 - *c);
        }
        let (w, h) = (size.width.0 as u32, size.height.0 as u32);
        let Some(buffer) = image::RgbaImage::from_raw(w, h, bytes) else {
            return Arc::clone(image);
        };
        let new = Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buffer)]));
        // As many pixels as 32 large pictures have.
        let pixels = |i: &gpui::RenderImage| i.size(0).width.0 as i64 * i.size(0).height.0 as i64;
        made.push((image.id, Arc::clone(&new)));
        while made.len() > 1 && made.iter().map(|m| pixels(&m.1)).sum::<i64>() > 32 * 960 * 960 {
            made.remove(0);
        }
        new
    })
}

/// Whether item `at` of a page is right below the paragraph before it.
pub(super) fn follows(items: &[PageItem], at: usize) -> bool {
    let para = |at: usize| match items.get(at) {
        Some(PageItem::Paragraph { para_idx, .. }) => Some(*para_idx),
        _ => None,
    };
    at > 0 && para(at).is_some_and(|p| p > 0 && para(at - 1) == Some(p - 1))
}
