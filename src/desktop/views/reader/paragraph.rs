//! A paragraph or heading of horizontal text.

use super::measure::ParaSet;
use super::*;
use crate::typography::DropCap;

/// Custom GPUI paragraph element powered by our CLREQ/KLREQ print-grade East Asian
/// typography engine (`crate::typography`), with exact character-level Shift-hover lookup,
/// word-status underlines, drag text selection, and right-click context menu.
pub(super) struct ReaderParagraph {
    pub(super) entity: Entity<YeduApp>,
    pub(super) book_id: String,
    pub(super) chapter_idx: usize,
    pub(super) para_idx: usize,
    pub(super) byte_offset: usize,
    pub(super) text: SharedString,
    pub(super) font_family: SharedString,
    pub(super) font_weight: FontWeight,
    pub(super) font_size: Pixels,
    pub(super) line_height: Pixels,
    pub(super) first_line_indent: f32,
    pub(super) typo_opts: TypographyOpts,
    pub(super) ink: Hsla,
    pub(super) page_rgb: u32,
    pub(super) dark_theme: bool,
    pub(super) secondary_ink: Hsla,
    pub(super) highlight_bg: Hsla,
    pub(super) search_bg: Hsla,
    pub(super) search_active_bg: Hsla,
    pub(super) search_active_border: Hsla,
    pub(super) search_ranges: Vec<Range<usize>>,
    pub(super) search_active_range: Option<Range<usize>>,
    pub(super) search_rects: MatchRects,
    pub(super) selection_bg: Hsla,
    pub(super) selection_range: Option<Range<usize>>,
    pub(super) tts_sent_bg: Hsla,
    pub(super) tts_sent_range: Option<Range<usize>>,
    pub(super) word_colors: [Hsla; 5],
    pub(super) highlight_underline: bool,
    pub(super) highlight_by_anki: bool,
    pub(super) highlight_statuses: u8,
    pub(super) tts_bg: Option<Hsla>,
    pub(super) highlights: Vec<Range<usize>>,
    pub(super) word_marks: Arc<Vec<WordMark>>,
    /// Ruby over this slice of the paragraph, byte ranges relative to `text`.
    pub(super) ruby: Vec<RubySpan>,
    /// Emphasis marks over this slice, as `ruby`.
    pub(super) emphasis: Vec<EmphasisSpan>,
    /// Marks go under the text unless the book says (Chinese, CLREQ);
    /// over it otherwise.
    pub(super) emphasis_under: bool,
    /// The book's inline start and end margins, px (plus percentage of box width).
    pub(super) margin_start: f32,
    pub(super) margin_end: f32,
    pub(super) margin_start_pct: f32,
    pub(super) margin_end_pct: f32,
    /// Block vertical padding in px (`ChapterDetails` `pad_top`/`pad_bottom`).
    pub(super) pad_top: f32,
    pub(super) pad_bottom: f32,
    /// Blockquote accent bar.
    pub(super) quote: bool,
    /// Per-side CSS borders `[top, right, bottom, left]`.
    pub(super) side_borders: [bool; 4],
    /// Internal/external EPUB `<a href>` links inside this slice.
    pub(super) links: Vec<ParaLink>,
    /// Inline saved passage highlights `(passage_id, byte_range_in_slice)`.
    pub(super) saved_ranges: Vec<(String, Range<usize>)>,
    pub(super) saved_bg: Hsla,
    pub(super) accent_color: Hsla,
    pub(super) border_color: Hsla,
    /// Inline EPUB CSS visual spans (colours flipped via `BookColors` on dark themes).
    pub(super) css_spans: Vec<StyledTextSpan>,
    /// The small pictures of the whole paragraph, as its spans number them.
    pub(super) pictures: Vec<LineImage>,
    /// Optional EPUB block background colour (dark-theme adjusted).
    pub(super) block_bg: Option<Hsla>,
    /// Optional EPUB block border `(color, width_px)` (dark-theme adjusted).
    pub(super) block_border: Option<(Hsla, f32)>,
    /// Block border radius in px.
    pub(super) block_radius: f32,
    /// True when this paragraph continues a multi-paragraph CSS box (`box_id`) from above or below.
    pub(super) box_join_top: bool,
    pub(super) box_join_bottom: bool,
    /// How far above the paragraph is that the box comes from, if it is on the page.
    pub(super) join_above: f32,
    pub(super) modifier: LookupModifier,
    pub(super) hover_targets: ReaderModifierLookupTargets,
    /// Optional UTF-8 byte prefix cutoff for paint-time VN typewriter reveal.
    /// Layout always runs on the full `text` so line breaks and height never jump.
    pub(super) reveal_bytes: Option<usize>,
    /// The initial `text` starts with.
    pub(super) drop: Option<DropCap>,
    /// The paragraph `text` is a part of, when it goes over a page.
    pub(super) whole: Option<ParaSet>,
}

/// A small picture in the text.
pub(super) struct LineImage {
    pub(super) size: (f32, f32),
    pub(super) image: Option<Arc<gpui::RenderImage>>,
    /// The byte of the slice it stands before.
    pub(super) at: usize,
    pub(super) link: Option<hanstat_reading_core::chapter::ChapterLink>,
}

/// Pre-laid-out VN heading element that reveals characters at paint time without shifting layout.
pub(super) struct VnHeadingText {
    pub(super) text: SharedString,
    pub(super) font_family: SharedString,
    pub(super) font_weight: FontWeight,
    pub(super) font_size: Pixels,
    pub(super) line_height: Pixels,
    pub(super) typo_opts: TypographyOpts,
    pub(super) ink: Hsla,
    pub(super) reveal_bytes: Option<usize>,
}

impl IntoElement for VnHeadingText {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for VnHeadingText {
    type RequestLayoutState = ();
    type PrepaintState = Arc<TypesetParagraph>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let text = self.text.clone();
        let font_family = self.font_family.clone();
        let font_weight = self.font_weight;
        let font_size = self.font_size;
        let line_height = self.line_height;
        let opts = self.typo_opts;

        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();

        let layout_id =
            window.request_measured_layout(style, move |known, available, window, cx| {
                let wrap_w = match known.width {
                    Some(w) => w,
                    None => match available.width {
                        AvailableSpace::Definite(w) => w,
                        AvailableSpace::MinContent => px(120.0),
                        AvailableSpace::MaxContent => px(640.0),
                    },
                }
                .max(px(80.0));
                let mut f = font(font_family.clone());
                f.weight = font_weight;
                f.fallbacks = Some(typo_fallbacks(opts));
                let ts = typeset_paragraph_cached(
                    &text,
                    &font_family,
                    f,
                    font_size,
                    line_height,
                    f32::from(wrap_w),
                    0.0,
                    opts,
                    &[],
                    window,
                    cx,
                );
                size(wrap_w, ts.height().max(line_height))
            });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let wrap_w = f32::from(bounds.size.width).max(80.0);
        let mut f = font(self.font_family.clone());
        f.weight = self.font_weight;
        f.fallbacks = Some(typo_fallbacks(self.typo_opts));
        typeset_paragraph_cached(
            &self.text,
            &self.font_family,
            f,
            self.font_size,
            self.line_height,
            wrap_w,
            0.0,
            self.typo_opts,
            &[],
            window,
            cx,
        )
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        typeset: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        typeset.paint_prefix(bounds.origin, self.ink, self.reveal_bytes, window);
    }
}

pub(super) fn color32_to_argb(c: hanstat_reading_core::style::Color32) -> u32 {
    ((c.a() as u32) << 24) | ((c.r() as u32) << 16) | ((c.g() as u32) << 8) | (c.b() as u32)
}

pub(super) fn book_text_hsla(
    c: hanstat_reading_core::style::Color32,
    page_rgb: u32,
    dark: bool,
) -> Hsla {
    let adjusted = hanstat_reading_core::theme::book_text_argb(
        color32_to_argb(c),
        0xff00_0000 | (page_rgb & 0x00ff_ffff),
        dark,
    );
    argb_to_hsla(adjusted)
}

pub(super) fn book_fill_hsla(c: hanstat_reading_core::style::Color32, dark: bool) -> Hsla {
    let adjusted = hanstat_reading_core::theme::book_fill_argb(color32_to_argb(c), dark);
    argb_to_hsla(adjusted)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn css_spans_in_slice(
    spans: &[InlineCssSpan],
    links: &[ParaLink],
    start: usize,
    len: usize,
    page_rgb: u32,
    dark: bool,
    accent: Hsla,
    slot_fonts: &[SharedString; 3],
) -> Vec<StyledTextSpan> {
    let mut out: Vec<StyledTextSpan> = spans
        .iter()
        .filter_map(|sp| {
            let s = sp.bytes.start.max(start);
            let end = sp.bytes.end.min(start + len);
            let font_family = match sp.family {
                1 => Some(slot_fonts[0].clone()),
                2 => Some(slot_fonts[1].clone()),
                3 => Some(slot_fonts[2].clone()),
                4 => Some(SharedString::from(if cfg!(target_os = "windows") {
                    "Consolas"
                } else if cfg!(target_os = "macos") {
                    "Menlo"
                } else {
                    "monospace"
                })),
                5 => Some(slot_fonts[0].clone()),
                _ => None,
            };
            (s < end).then(|| StyledTextSpan {
                bytes: s - start..end - start,
                color: sp.color.map(|c| book_text_hsla(c, page_rgb, dark)),
                background: sp.background.map(|c| book_fill_hsla(c, dark)),
                underline: sp.underline,
                underline_wavy: sp.underline_wavy,
                overline: sp.overline,
                strike: sp.strike,
                italic: sp.italic || sp.family == 5,
                bold: sp.bold,
                small_caps: sp.small_caps,
                text_transform: sp.text_transform,
                opacity: sp.opacity,
                valign: sp.valign,
                font_family,
                object: None,
                picture: 0,
                scale: sp.scale,
            })
        })
        .collect();
    for lk in links {
        let s = lk.bytes.start.max(start);
        let end = lk.bytes.end.min(start + len);
        if s < end {
            out.push(StyledTextSpan {
                bytes: s - start..end - start,
                color: Some(accent),
                background: None,
                underline: true,
                underline_wavy: false,
                overline: false,
                strike: false,
                italic: false,
                bold: false,
                small_caps: false,
                text_transform: 0,
                opacity: 1.0,
                valign: 0,
                font_family: None,
                object: None,
                picture: 0,
                scale: 0.0,
            });
        }
    }
    out
}

/// The ruby spans that fall in `start..start + len` of a paragraph, made
/// relative to that slice (a paragraph split across pages).
pub(super) fn ruby_in_slice(spans: &[RubySpan], start: usize, len: usize) -> Vec<RubySpan> {
    spans
        .iter()
        .filter_map(|r| {
            let s = r.bytes.start.max(start);
            let e = r.bytes.end.min(start + len);
            (s < e).then(|| RubySpan {
                bytes: s - start..e - start,
                text: r.text.clone(),
                generated: r.generated,
            })
        })
        .collect()
}

/// The emphasis spans in `start..start + len`, relative to that slice.
pub(super) fn emphasis_in_slice(
    spans: &[EmphasisSpan],
    start: usize,
    len: usize,
) -> Vec<EmphasisSpan> {
    spans
        .iter()
        .filter_map(|e| {
            let s = e.bytes.start.max(start);
            let end = e.bytes.end.min(start + len);
            (s < end).then(|| EmphasisSpan {
                bytes: s - start..end - start,
                ..e.clone()
            })
        })
        .collect()
}

/// A paragraph's typesetting options with the book's alignment (`None`:
/// the reader's own, as for Chinese and Korean).
/// The fallback chain for paragraphs set with `opts`.
pub(crate) fn typo_fallbacks(opts: TypographyOpts) -> gpui::FontFallbacks {
    use hanstat_reading_core::typeset::ScriptLang;
    let script = if opts.japanese {
        ScriptLang::Ja
    } else if opts.korean {
        ScriptLang::Ko
    } else if opts.traditional {
        ScriptLang::ZhHant
    } else {
        ScriptLang::ZhHans
    };
    crate::icons::cjk_fallbacks_for(script)
}

pub(super) fn para_typo_opts(
    mut opts: TypographyOpts,
    align: Option<ParaAlign>,
    word_break: Option<hanstat_reading_core::style::WordBreak>,
    hyphens: Option<hanstat_reading_core::style::Hyphens>,
    justify: bool,
    elem_lang: Option<&str>,
) -> TypographyOpts {
    match align {
        Some(ParaAlign::End) => opts.end_aligned = true,
        Some(ParaAlign::Center) => opts.centered = true,
        _ => {}
    }
    if !justify {
        opts.justify = false;
    }
    if opts.korean {
        match word_break {
            Some(hanstat_reading_core::style::WordBreak::KeepAll) => {
                opts.ko_breaks = crate::typography::KoBreaks::Words;
            }
            Some(hanstat_reading_core::style::WordBreak::BreakAll) => {
                opts.ko_breaks = crate::typography::KoBreaks::Syllables;
            }
            _ => {}
        }
    }
    if let Some(latin) = opts.latin.as_mut() {
        if let Some(h) = hyphens {
            latin.hyphenate = match h {
                hanstat_reading_core::style::Hyphens::None => {
                    hanstat_reading_core::typeset::HyphenationMode::Off
                }
                hanstat_reading_core::style::Hyphens::Manual => {
                    hanstat_reading_core::typeset::HyphenationMode::Manual
                }
                hanstat_reading_core::style::Hyphens::Auto => {
                    hanstat_reading_core::typeset::HyphenationMode::Auto
                }
            };
        } else if let Some(tag) = elem_lang {
            // EPUB 3.3 `xml:lang` / `lang`: don't apply the book's hyphenation dictionary
            // to a foreign-language paragraph/quote.
            let primary = tag
                .split(['-', '_'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let book_primary = latin.lang.tag().split('-').next().unwrap_or("");
            if !primary.is_empty() && primary != book_primary {
                latin.hyphenate = hanstat_reading_core::typeset::HyphenationMode::Manual;
            }
        }
    }
    opts
}

/// Paints a one-character `shaped` mark of `size` with its ink centred on
/// `(cx, cy)`: marks (﹅, ●, △) sit anywhere in their em box, and the box
/// differs by font, so centring the box leaves them off centre.
pub(super) fn paint_mark_centred(
    shaped: &gpui::ShapedLine,
    mark: &str,
    size: f32,
    cx: f32,
    cy: f32,
    window: &mut Window,
    app: &mut App,
) {
    let asc = f32::from(shaped.ascent);
    let desc = f32::from(shaped.descent);
    let baseline = (size - (asc + desc)) * 0.5 + asc;
    let ink = shaped
        .runs
        .first()
        .zip(mark.chars().next())
        .and_then(|(run, ch)| {
            window
                .text_system()
                .typographic_bounds(run.font_id, px(size), ch)
                .ok()
        })
        .filter(|b| b.size.width > px(0.0) && b.size.height > px(0.0));
    // The bounds are y-up from the baseline.
    let (ix, iy) = match ink {
        Some(b) => (
            f32::from(b.origin.x) + f32::from(b.size.width) * 0.5,
            baseline - (f32::from(b.origin.y) + f32::from(b.size.height) * 0.5),
        ),
        None => (f32::from(shaped.width) * 0.5, size * 0.5),
    };
    let _ = shaped.paint(point(px(cx - ix), px(cy - iy)), px(size), window, app);
}

/// Characters that get an emphasis mark: delegates to shared `typeset::takes_emphasis`.
pub(super) fn takes_emphasis(c: char) -> bool {
    hanstat_reading_core::typeset::takes_emphasis(c)
}

/// What [`paint_ruby`] draws, over text that is typeset already.
pub(crate) struct RubyPaint<'a> {
    pub(crate) text: &'a str,
    pub(crate) ruby: &'a [RubySpan],
    pub(crate) font_family: &'a SharedString,
    pub(crate) opts: TypographyOpts,
    pub(crate) ink: Hsla,
    pub(crate) generated_ink: Hsla,
    pub(crate) reveal_bytes: Option<usize>,
}

/// Ruby: drawn in the space above each line's em box; the text's own
/// layout is untouched. Place all runs on the line so settled positions never shift,
/// then paint only runs whose base has been revealed.
pub(crate) fn paint_ruby(
    typeset: &TypesetParagraph,
    of: &RubyPaint,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let fs = f32::from(typeset.font_size);
    let lh = f32::from(typeset.line_height);
    if of.ruby.is_empty() {
        return;
    }
    let Some(rs) = ruby_size(fs, lh - fs) else {
        return;
    };
    let v_pad = ((lh - fs) * 0.32).max(1.0);
    let mut f = font(of.font_family.clone());
    f.fallbacks = Some(typo_fallbacks(of.opts));
    let is_sans = {
        let lower = of.font_family.to_ascii_lowercase();
        lower.contains("sans")
            || lower.contains("gothic")
            || lower.contains("pingfang")
            || of.font_family.contains('黑')
            || of.font_family.contains('ゴ')
    };
    let mut pinyin_f = font(if is_sans { "Segoe UI" } else { "Georgia" });
    pinyin_f.fallbacks = Some(gpui::FontFallbacks::from_fonts(if is_sans {
        vec![
            "Noto Sans".to_owned(),
            "Helvetica Neue".to_owned(),
            "DejaVu Sans".to_owned(),
        ]
    } else {
        vec![
            "Times New Roman".to_owned(),
            "Noto Serif".to_owned(),
            "DejaVu Serif".to_owned(),
        ]
    }));
    let ink = with_alpha(of.ink, 0.9);
    let gen_ink = with_alpha(of.generated_ink, 0.9);
    let shape = |t: String, generated: bool, pinyin: bool, window: &mut Window| {
        let run = gpui::TextRun {
            len: t.len(),
            font: if pinyin { pinyin_f.clone() } else { f.clone() },
            color: if generated { gen_ink } else { ink },
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(SharedString::from(t), px(rs), &[run], None)
    };
    // Per line: (line top, base runs, their reading characters, whether revealed).
    type RubyLine = (f32, Vec<RubyRun>, Vec<Vec<gpui::ShapedLine>>, Vec<bool>);
    let mut lines: Vec<RubyLine> = Vec::new();
    for span in of.ruby {
        let span_revealed = of.reveal_bytes.is_none_or(|lim| span.bytes.end <= lim);
        let rects = typeset.highlight_rects(bounds, &span.bytes);
        let widths: Vec<f32> = rects.iter().map(|b| f32::from(b.size.width)).collect();
        for (rect, part) in rects.iter().zip(split_ruby(&span.text, &widths)) {
            if part.is_empty() {
                continue;
            }
            let top = f32::from(rect.origin.y) - v_pad;
            let is_pinyin = hanstat_reading_core::typeset::is_pinyin_reading(&part);
            let glyphs: Vec<gpui::ShapedLine> = part
                .chars()
                .map(|c| shape(c.to_string(), span.generated, is_pinyin, window))
                .collect();
            let adv: Vec<f32> = glyphs.iter().map(|g| f32::from(g.width)).collect();
            let b0 = f32::from(rect.origin.x);
            let b1 = f32::from(rect.origin.x + rect.size.width);
            let mut run = if is_pinyin {
                RubyRun::pinyin(b0, b1, adv)
            } else {
                RubyRun::kana(b0, b1, adv)
            };
            // JLREQ §3.3.8: limit ruby overhang against adjacent kanji vs kana.
            if let Some(prev_ch) = of.text[..span.bytes.start].chars().next_back() {
                run.max_overhang_l = if hanstat_reading_core::chars::is_han(prev_ch) {
                    0.0
                } else {
                    rs
                };
            }
            if let Some(next_ch) = of.text[span.bytes.end..].chars().next() {
                run.max_overhang_r = if hanstat_reading_core::chars::is_han(next_ch) {
                    0.0
                } else {
                    rs
                };
            }
            match lines.iter_mut().find(|l| (l.0 - top).abs() < 0.5) {
                Some(l) => {
                    l.1.push(run);
                    l.2.push(glyphs);
                    l.3.push(span_revealed);
                }
                None => lines.push((top, vec![run], vec![glyphs], vec![span_revealed])),
            }
        }
    }
    for (top, mut runs, mut glyphs, revealed_flags) in lines {
        let mut order: Vec<usize> = (0..runs.len()).collect();
        order.sort_by(|&a, &b| runs[a].b0.total_cmp(&runs[b].b0));
        let sorted_runs: Vec<RubyRun> = order
            .iter()
            .map(|&k| RubyRun {
                b0: runs[k].b0,
                b1: runs[k].b1,
                advances: std::mem::take(&mut runs[k].advances),
                solid: runs[k].solid,
                max_overhang_l: runs[k].max_overhang_l,
                max_overhang_r: runs[k].max_overhang_r,
            })
            .collect();
        let placed = place_ruby(
            &sorted_runs,
            f32::from(bounds.origin.x),
            f32::from(bounds.right()),
        );
        let em_top = top + (lh - fs) * 0.5;
        let y = em_top - rs - 1.0;
        for (pos, &k) in placed.iter().zip(&order) {
            if !revealed_flags[k] {
                continue;
            }
            for (x, g) in pos.iter().zip(std::mem::take(&mut glyphs[k])) {
                let _ = g.paint(point(px(*x), px(y)), px(rs), window, cx);
            }
        }
    }
}

/// Ruby bases of more than one character and `sup`/`sub` spans bound to their base:
/// kept on one line (JLREQ §3.3.6, KLREQ §7.1.4 #6).
pub(super) fn kept_ranges(
    text: &str,
    ruby: &[RubySpan],
    spans: &[StyledTextSpan],
) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = ruby
        .iter()
        .filter(|r| {
            text.get(r.bytes.clone())
                .is_some_and(|b| b.chars().nth(1).is_some())
        })
        .map(|r| r.bytes.clone())
        .collect();
    for sp in spans.iter().filter(|s| s.valign != 0) {
        if sp.bytes.start > 0
            && sp.bytes.end <= text.len()
            && let Some((prev_start, _)) = text[..sp.bytes.start].char_indices().next_back()
        {
            out.push(prev_start..sp.bytes.end);
        }
    }
    out
}

impl ReaderParagraph {
    pub(super) fn reveal_bytes(mut self, bytes: Option<usize>) -> Self {
        self.reveal_bytes = bytes;
        self
    }

    /// What this is typeset with.
    fn set(&self) -> ParaSet {
        if let Some(whole) = &self.whole {
            return whole.clone();
        }
        ParaSet {
            text: self.text.clone(),
            font_family: self.font_family.clone(),
            font_weight: self.font_weight,
            font_size: self.font_size,
            line_height: self.line_height,
            indent: self.first_line_indent,
            opts: self.typo_opts,
            keep: kept_ranges(&self.text, &self.ruby, &self.css_spans).into(),
            spans: self.css_spans.clone(),
            drop: self.drop,
            only: None,
        }
    }

    /// `bounds` less the book's inline margins (fixed + percentage, capped at 45%) and vertical padding.
    pub(super) fn inner(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let total_w = f32::from(bounds.size.width);
        let mut ms = (self.margin_start + self.margin_start_pct * total_w).max(0.0);
        let mut me = (self.margin_end + self.margin_end_pct * total_w).max(0.0);
        let cap = total_w * 0.45;
        if ms + me > cap && ms + me > 0.0 {
            let s = cap / (ms + me);
            ms *= s;
            me *= s;
        }
        let w = (bounds.size.width - px(ms + me)).max(px(24.0));
        let h = (bounds.size.height - px(self.pad_top + self.pad_bottom)).max(px(1.0));
        Bounds::new(
            point(bounds.origin.x + px(ms), bounds.origin.y + px(self.pad_top)),
            size(w, h),
        )
    }
}

pub(super) struct ParagraphPrepaint {
    pub(super) typeset: Arc<TypesetParagraph>,
    pub(super) hitbox: Hitbox,
    /// Where the small pictures are, and the hitbox of those that lead somewhere.
    pub(super) pictures: Vec<(usize, Bounds<Pixels>, Option<Hitbox>)>,
}

impl IntoElement for ReaderParagraph {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for ReaderParagraph {
    type RequestLayoutState = ();
    type PrepaintState = ParagraphPrepaint;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::NamedInteger(
            SharedString::from("reader-para-el"),
            self.para_idx as u64,
        ))
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let set = self.set();
        let line_height = self.line_height;
        let margin_start = self.margin_start;
        let margin_end = self.margin_end;
        let margin_start_pct = self.margin_start_pct;
        let margin_end_pct = self.margin_end_pct;
        let pad_v = self.pad_top + self.pad_bottom;

        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();

        let layout_id =
            window.request_measured_layout(style, move |known, available, window, cx| {
                let wrap_w = match known.width {
                    Some(w) => w,
                    None => match available.width {
                        AvailableSpace::Definite(w) => w,
                        AvailableSpace::MinContent => px(120.0),
                        AvailableSpace::MaxContent => px(640.0),
                    },
                }
                .max(px(24.0));
                let outer_w = wrap_w;
                let total_w = f32::from(outer_w);
                let margins = ((margin_start + margin_start_pct * total_w).max(0.0)
                    + (margin_end + margin_end_pct * total_w).max(0.0))
                .min(total_w * 0.45);
                let wrap_w = (wrap_w - px(margins)).max(px(24.0));

                let ts = set.typeset(f32::from(wrap_w), window, cx);
                size(outer_w, ts.height().max(line_height) + px(pad_v))
            });

        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let inner = self.inner(bounds);
        let typeset = self.set().typeset(f32::from(inner.size.width), window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let (lh, pad) = (
            typeset.line_height,
            self.font_size * super::measure::PICTURE_PAD,
        );
        let mut pictures = Vec::new();
        for (row, line) in typeset.lines.iter().enumerate() {
            for &(k, x) in &line.pictures {
                let Some(picture) = self.pictures.get(k) else {
                    continue;
                };
                let (w, h) = (px(picture.size.0), px(picture.size.1));
                let top = inner.origin.y + lh * row as f32 + (lh - h) / 2.0;
                let at = Bounds::new(point(inner.origin.x + px(x) + pad, top), size(w, h));
                let link = picture.link.is_some() && self.reveal_bytes.is_none();
                let hit = link.then(|| window.insert_hitbox(at, HitboxBehavior::Normal));
                pictures.push((k, at, hit));
            }
        }
        ParagraphPrepaint {
            typeset,
            hitbox,
            pictures,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let reveal_bytes = self.reveal_bytes;
        if reveal_bytes == Some(0) {
            return;
        }
        let clip_range = |r: &Range<usize>| -> Option<Range<usize>> {
            let end = reveal_bytes.map_or(r.end, |lim| r.end.min(lim));
            (r.start < end).then_some(r.start..end)
        };

        let outer_bounds = bounds;
        if let Some(bg) = self.block_bg {
            let top_ext = (self.join_above - 2.0).max(2.0);
            let bot_ext = 2.0;
            let box_bounds = Bounds::new(
                point(bounds.origin.x - px(4.0), bounds.origin.y - px(top_ext)),
                size(
                    bounds.size.width + px(8.0),
                    bounds.size.height + px(top_ext + bot_ext),
                ),
            );
            let r = self.block_radius.max(3.0);
            let corners = gpui::Corners {
                top_left: px(if self.box_join_top { 0.0 } else { r }),
                top_right: px(if self.box_join_top { 0.0 } else { r }),
                bottom_right: px(if self.box_join_bottom { 0.0 } else { r }),
                bottom_left: px(if self.box_join_bottom { 0.0 } else { r }),
            };
            let mut quad = fill(box_bounds, bg).corner_radii(corners);
            if let Some((bc, bw)) = self.block_border {
                quad = quad.border_color(bc).border_widths(gpui::Edges {
                    top: px(if self.box_join_top { 0.0 } else { bw }),
                    right: px(bw),
                    bottom: px(if self.box_join_bottom { 0.0 } else { bw }),
                    left: px(bw),
                });
            }
            window.paint_quad(quad);
        } else if let Some((bc, bw)) = self.block_border {
            let top_ext = (self.join_above - 2.0).max(2.0);
            let bot_ext = 2.0;
            let box_bounds = Bounds::new(
                point(bounds.origin.x - px(4.0), bounds.origin.y - px(top_ext)),
                size(
                    bounds.size.width + px(8.0),
                    bounds.size.height + px(top_ext + bot_ext),
                ),
            );
            let r = self.block_radius.max(2.0);
            let corners = gpui::Corners {
                top_left: px(if self.box_join_top { 0.0 } else { r }),
                top_right: px(if self.box_join_top { 0.0 } else { r }),
                bottom_right: px(if self.box_join_bottom { 0.0 } else { r }),
                bottom_left: px(if self.box_join_bottom { 0.0 } else { r }),
            };
            let quad = fill(box_bounds, gpui::transparent_black())
                .corner_radii(corners)
                .border_color(bc)
                .border_widths(gpui::Edges {
                    top: px(if self.box_join_top { 0.0 } else { bw }),
                    right: px(bw),
                    bottom: px(if self.box_join_bottom { 0.0 } else { bw }),
                    left: px(bw),
                });
            window.paint_quad(quad);
        }
        // Per-side EPUB CSS borders (top, right, bottom, left) & blockquote accent bar.
        if self.quote {
            let bar_x = outer_bounds.origin.x + px((self.margin_start - 10.0).max(0.0));
            window.paint_quad(
                fill(
                    Bounds::new(
                        point(bar_x, outer_bounds.origin.y + px(2.0)),
                        size(px(3.0), (outer_bounds.size.height - px(4.0)).max(px(8.0))),
                    ),
                    with_alpha(self.accent_color, 0.55),
                )
                .corner_radii(px(1.5)),
            );
        }
        if self.side_borders.iter().any(|&b| b) && self.block_border.is_none() {
            let up = px(self.join_above);
            let outer_bounds = Bounds::new(
                point(outer_bounds.origin.x, outer_bounds.origin.y - up),
                size(outer_bounds.size.width, outer_bounds.size.height + up),
            );
            let bc = with_alpha(self.border_color, 0.85);
            if self.side_borders[0] {
                window.paint_quad(fill(
                    Bounds::new(outer_bounds.origin, size(outer_bounds.size.width, px(1.0))),
                    bc,
                ));
            }
            if self.side_borders[2] {
                window.paint_quad(fill(
                    Bounds::new(
                        point(outer_bounds.origin.x, outer_bounds.bottom() - px(1.0)),
                        size(outer_bounds.size.width, px(1.0)),
                    ),
                    bc,
                ));
            }
            if self.side_borders[3] && !self.quote {
                window.paint_quad(fill(
                    Bounds::new(outer_bounds.origin, size(px(2.0), outer_bounds.size.height)),
                    bc,
                ));
            }
            if self.side_borders[1] {
                window.paint_quad(fill(
                    Bounds::new(
                        point(outer_bounds.right() - px(2.0), outer_bounds.origin.y),
                        size(px(2.0), outer_bounds.size.height),
                    ),
                    bc,
                ));
            }
        }
        if let Some(bg) = self.tts_bg {
            window.paint_quad(fill(bounds, bg).corner_radii(px(6.0)));
        }
        // The text sits inside the book's margins.
        let bounds = self.inner(bounds);

        let typeset = prepaint.typeset.clone();

        // Inline saved passage highlights (soft warm tint; clickable to view/edit private note)
        for (_, sr) in &self.saved_ranges {
            let Some(vis) = clip_range(sr) else {
                continue;
            };
            for rect in typeset.highlight_rects(bounds, &vis) {
                window.paint_quad(fill(rect, self.saved_bg).corner_radii(px(3.0)));
            }
        }

        // Word-status highlights (background tint or crisp rounded underline)
        for mark in self.word_marks.iter() {
            if self.highlight_by_anki
                && !crate::reader_state::highlight_status_visible(
                    mark.status,
                    self.highlight_statuses,
                )
            {
                continue;
            }
            let Some(vis) = clip_range(&mark.byte_range) else {
                continue;
            };
            let base_col = match mark.status {
                Status::NotInAnki => self.word_colors[0],
                Status::New => self.word_colors[1],
                Status::Learning => self.word_colors[2],
                Status::Young => self.word_colors[3],
                Status::Mature | Status::Listed => self.word_colors[4],
            };
            if self.highlight_underline {
                let alpha = match mark.status {
                    Status::NotInAnki | Status::Learning => 0.88,
                    Status::New => 0.85,
                    Status::Young => 0.78,
                    Status::Mature | Status::Listed => 0.65,
                };
                let col = with_alpha(base_col, alpha);
                for rect in typeset.highlight_rects(bounds, &vis) {
                    let ul = Bounds::new(
                        point(rect.origin.x + px(1.0), rect.bottom() - px(1.5)),
                        size((rect.size.width - px(2.0)).max(px(4.0)), px(2.0)),
                    );
                    window.paint_quad(fill(ul, col).corner_radii(px(1.0)));
                }
            } else {
                let col = with_alpha(base_col, if self.dark_theme { 0.24 } else { 0.20 });
                for rect in typeset.highlight_rects(bounds, &vis) {
                    window.paint_quad(fill(rect, col).corner_radii(px(3.0)));
                }
            }
        }

        // Active TTS sentence highlight
        if let Some(sr) = self.tts_sent_range.as_ref().and_then(clip_range) {
            for rect in typeset.highlight_rects(bounds, &sr) {
                window.paint_quad(fill(rect, self.tts_sent_bg).corner_radii(px(4.0)));
            }
        }

        // In-book search highlights (passive matches + distinct active hit)
        for range in &self.search_ranges {
            if self.search_active_range.as_ref() == Some(range) {
                continue;
            }
            let Some(vis) = clip_range(range) else {
                continue;
            };
            for rect in typeset.highlight_rects(bounds, &vis) {
                window.paint_quad(fill(rect, self.search_bg).corner_radii(px(3.0)));
            }
        }
        if let Some(active) = self.search_active_range.as_ref().and_then(clip_range) {
            for rect in typeset.highlight_rects(bounds, &active) {
                let clip = window.content_mask().bounds;
                self.search_rects.borrow_mut().push((rect, clip));
                window.paint_quad(fill(rect, self.search_active_bg).corner_radii(px(4.0)));
                let ul = Bounds::new(
                    point(rect.origin.x + px(1.0), rect.bottom() - px(2.0)),
                    size((rect.size.width - px(2.0)).max(px(4.0)), px(2.0)),
                );
                window.paint_quad(fill(ul, self.search_active_border).corner_radii(px(1.0)));
            }
        }

        // Drag-selected text highlight
        if let Some(sel) = self.selection_range.as_ref().and_then(clip_range) {
            for rect in typeset.highlight_rects(bounds, &sel) {
                window.paint_quad(fill(rect, self.selection_bg).corner_radii(px(3.0)));
            }
        }

        // Looked-up word highlight (ONLY the exact matched word!)
        for range in &self.highlights {
            let Some(vis) = clip_range(range) else {
                continue;
            };
            for rect in typeset.highlight_rects(bounds, &vis) {
                window.paint_quad(fill(rect, self.highlight_bg).corner_radii(px(4.0)));
            }
        }

        typeset.paint_styled_prefix(
            bounds.origin,
            self.ink,
            &self.css_spans,
            reveal_bytes,
            window,
        );

        for (k, at, hit) in &prepaint.pictures {
            let picture = &self.pictures[*k];
            if reveal_bytes.is_some_and(|lim| picture.at >= lim) {
                continue;
            }
            if let Some(image) = picture.image.clone() {
                let _ = window.paint_image(*at, gpui::Corners::default(), image, 0, false);
            }
            let (Some(hit), Some(link)) = (hit, picture.link.clone()) else {
                continue;
            };
            window.set_cursor_style(CursorStyle::PointingHand, hit);
            let (hit, entity) = (hit.clone(), self.entity.clone());
            // Before the paragraph has it, which would begin a selection.
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Capture
                    && ev.button == MouseButton::Left
                    && hit.is_hovered(window)
                {
                    cx.stop_propagation();
                    entity.update(cx, |app, cx| {
                        let fragment = link.fragment.as_deref();
                        app.follow_epub_link(link.spine as usize, fragment, link.footnote, cx)
                    });
                }
            });
        }

        paint_ruby(
            &typeset,
            &RubyPaint {
                text: &self.text,
                ruby: &self.ruby,
                font_family: &self.font_family,
                opts: self.typo_opts,
                ink: self.ink,
                generated_ink: self.secondary_ink,
                reveal_bytes,
            },
            bounds,
            window,
            cx,
        );
        let fs = f32::from(self.font_size);
        let lh = f32::from(self.line_height);

        // Emphasis marks (傍点): a mark centred over (or under) each character,
        // in the space between lines; the text does not move.
        if !self.emphasis.is_empty()
            && let Some(ms) = ruby_size(fs, lh - fs)
        {
            let mut f = font(self.font_family.clone());
            f.fallbacks = Some(typo_fallbacks(self.typo_opts));
            let default_ink = with_alpha(self.ink, 0.9);
            let half_lead = (lh - fs) * 0.5;
            for span in &self.emphasis {
                let default_under = span.under.unwrap_or(self.emphasis_under);
                let mark = span.mark.mark_for(false, self.emphasis_under).to_owned();
                if mark.is_empty() {
                    continue;
                }
                let ink = span
                    .color
                    .map(|c| with_alpha(book_text_hsla(c, self.page_rgb, self.dark_theme), 0.9))
                    .unwrap_or(default_ink);
                let run = gpui::TextRun {
                    len: mark.len(),
                    font: f.clone(),
                    color: ink,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    SharedString::from(mark.clone()),
                    px(ms),
                    &[run],
                    None,
                );
                for (row, line) in typeset.lines.iter().enumerate() {
                    let line_top = f32::from(bounds.origin.y) + row as f32 * lh;
                    for atom in &line.atoms {
                        let b = atom.byte_range.start;
                        if reveal_bytes.is_some_and(|lim| b >= lim) {
                            continue;
                        }
                        if b < span.bytes.start || b >= span.bytes.end {
                            continue;
                        }
                        if !self.text[b..].chars().next().is_some_and(takes_emphasis) {
                            continue;
                        }
                        // Prevent ruby + emphasis overlap (JLREQ §3.3.9): if ruby already sits
                        // above this character, move the emphasis mark below it.
                        let has_ruby = self
                            .ruby
                            .iter()
                            .any(|r| b >= r.bytes.start && b < r.bytes.end);
                        let under = default_under || has_ruby;
                        let y = if under {
                            line_top + half_lead + fs + 1.0 + ms * 0.5
                        } else {
                            line_top + half_lead - 1.0 - ms * 0.5
                        };
                        let cx_ = f32::from(bounds.origin.x) + atom.hit_x + atom.hit_w * 0.5;
                        paint_mark_centred(&shaped, &mark, ms, cx_, y, window, cx);
                    }
                }
            }
        }

        // Modifier-key hover lookup AND drag-selection extension
        let hitbox = prepaint.hitbox.clone();
        let entity = self.entity.clone();
        let text = self.text.clone();
        let chapter_idx = self.chapter_idx;
        let para_idx = self.para_idx;
        let byte_offset = self.byte_offset;
        let line_height = self.line_height;
        let font_size = self.font_size;
        let modifier = self.modifier;
        let ts_for_move = typeset.clone();
        let has_above_mark = !self.ruby.is_empty()
            || self
                .emphasis
                .iter()
                .any(|s| !s.under.unwrap_or(self.emphasis_under));
        let ruby_above = if has_above_mark && let Some(rs) = ruby_size(fs, lh - fs) {
            let v_pad = ((lh - fs) * 0.32).max(1.0);
            (v_pad - (lh - fs) * 0.5 + rs + 1.0).max(0.0)
        } else {
            0.0
        };

        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase != gpui::DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                return;
            }
            let watch_auto_hide = {
                let app_r = entity.read(cx);
                app_r.dict_engine.config.auto_hide && app_r.active_lookup.is_some()
            };
            if ev.pressed_button != Some(MouseButton::Left)
                && !modifier.is_held(&ev.modifiers)
                && !watch_auto_hide
            {
                return;
            }
            let local = point(
                ev.position.x - bounds.origin.x,
                ev.position.y - bounds.origin.y,
            );
            let Some(byte_idx) = ts_for_move.char_start_at(local) else {
                return;
            };
            if reveal_bytes.is_some_and(|lim| byte_idx >= lim) {
                return;
            }

            if ev.pressed_button == Some(MouseButton::Left) {
                let end_b = text[byte_idx..]
                    .chars()
                    .next()
                    .map(|c| byte_idx + c.len_utf8())
                    .unwrap_or(byte_idx);
                entity.update(cx, |app, cx| {
                    if app.reader_selecting
                        && let Some(sel) = &mut app.reader_selection
                        && sel.chapter_idx == chapter_idx
                        && sel.para_idx == para_idx
                        && sel.text_start == byte_offset
                    {
                        sel.focus_byte = end_b;
                        let r = sel.byte_range();
                        if r.end <= text.len()
                            && text.is_char_boundary(r.start)
                            && text.is_char_boundary(r.end)
                        {
                            sel.text = text[r].trim_matches('　').to_owned();
                        }
                        cx.notify();
                    }
                });
                return;
            }

            let mod_held = modifier.is_held(&ev.modifiers);
            entity.update(cx, |app, cx| {
                app.note_pointer_on_text(ev.position);
                if !mod_held {
                    return;
                }
                app.schedule_or_trigger_reader_hover_lookup(
                    chapter_idx,
                    para_idx,
                    byte_offset,
                    byte_idx,
                    &text,
                    Bounds::new(
                        point(ev.position.x, ev.position.y),
                        size(font_size, line_height),
                    ),
                    Some(LookupAnchor::horizontal(
                        Arc::clone(&ts_for_move),
                        bounds,
                        ruby_above,
                    )),
                    cx,
                );
            });
        });

        if reveal_bytes.is_none() {
            self.hover_targets.register_paragraph(
                prepaint.hitbox.clone(),
                bounds,
                chapter_idx,
                para_idx,
                byte_offset,
                self.text.clone(),
                font_size,
                line_height,
                typeset.clone(),
                ruby_above,
            );
        }

        let entity_click = self.entity.clone();
        let hitbox_click = prepaint.hitbox.clone();
        let ts_for_click = typeset;
        let text_for_click = self.text.clone();
        let links_for_click = self.links.clone();
        let saved_for_click = self.saved_ranges.clone();
        let book_id_for_click = self.book_id.clone();
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            if phase != gpui::DispatchPhase::Bubble || !hitbox_click.is_hovered(window) {
                return;
            }
            if ev.button == MouseButton::Right {
                let local = point(
                    ev.position.x - bounds.origin.x,
                    ev.position.y - bounds.origin.y,
                );
                let byte_idx = ts_for_click.char_start_at(local);
                if reveal_bytes.is_some_and(|lim| byte_idx.is_none_or(|b| b >= lim)) {
                    return;
                }
                let (clicked_sentence, sent_ctx) =
                    sentence_and_context_at(&text_for_click, byte_idx);
                let hit_saved_id = byte_idx.and_then(|b| {
                    saved_for_click
                        .iter()
                        .find(|(_, r)| b >= r.start && b < r.end)
                        .map(|(id, _)| id.clone())
                });
                let pos = ev.position;
                entity_click.update(cx, |app, cx| {
                    let has_sel = app
                        .reader_selection
                        .as_ref()
                        .is_some_and(|s| !s.text.trim().is_empty());
                    let saved_item_id = if has_sel { None } else { hit_saved_id.clone() };
                    let chosen = if has_sel {
                        app.reader_selection
                            .as_ref()
                            .map(|s| s.text.clone())
                            .unwrap_or_else(|| clicked_sentence.clone())
                    } else {
                        clicked_sentence.clone()
                    };
                    let mut context = if has_sel {
                        let para_trim = text_for_click.trim_matches('　').trim();
                        if para_trim != chosen.trim() && !para_trim.is_empty() {
                            Some(para_trim.to_owned())
                        } else {
                            None
                        }
                    } else {
                        sent_ctx.clone()
                    };
                    if context.is_none() && para_idx > 0 {
                        context = app
                            .store
                            .open_book
                            .as_ref()
                            .and_then(|b| b.chapters.get(chapter_idx))
                            .and_then(|c| c.paragraphs.get(para_idx - 1))
                            .map(|p| {
                                let t = p.trim_matches('　').trim();
                                let cnt = t.chars().count();
                                if cnt > 220 {
                                    t.char_indices()
                                        .nth(cnt - 220)
                                        .map_or(t, |(i, _)| &t[i..])
                                        .to_owned()
                                } else {
                                    t.to_owned()
                                }
                            })
                            .filter(|s| !s.is_empty());
                    }
                    app.reader_context_menu = Some(ReaderContextMenu {
                        position: pos,
                        in_note: chapter_idx == NOTE_CHAPTER,
                        para_idx,
                        text: chosen,
                        context,
                        saved_item_id,
                    });
                    cx.notify();
                });
                return;
            }
            if ev.button == MouseButton::Left
                && reveal_bytes.is_none()
                && !modifier.is_modifier_held(&ev.modifiers)
            {
                let local = point(
                    ev.position.x - bounds.origin.x,
                    ev.position.y - bounds.origin.y,
                );
                let byte_idx = ts_for_click.char_start_at(local);
                if let Some(b) = byte_idx {
                    if let Some(lk) = links_for_click
                        .iter()
                        .find(|l| b >= l.bytes.start && b < l.bytes.end)
                        .cloned()
                    {
                        cx.stop_propagation();
                        entity_click.update(cx, |app, cx| {
                            app.follow_epub_link(lk.spine, lk.fragment.as_deref(), lk.footnote, cx)
                        });
                        return;
                    }
                    if ev.click_count >= 2
                        && let Some((item_id, _)) = saved_for_click
                            .iter()
                            .find(|(_, r)| b >= r.start && b < r.end)
                            .cloned()
                    {
                        let bid = book_id_for_click.clone();
                        cx.stop_propagation();
                        entity_click.update(cx, |app, cx| {
                            app.reader_context_menu = None;
                            app.close_all_popups();
                            app.open_saved_item_note_editor(bid, item_id, false, cx);
                        });
                        return;
                    }
                }
                entity_click.update(cx, |app, cx| {
                    app.reader_context_menu = None;
                    app.close_all_popups();
                    // Click-to-jump while Read Aloud is active (non-VN modes; in VN mode clicking advances)
                    if app.reader_layout != ReaderLayoutMode::VisualNovel
                        && chapter_idx != NOTE_CHAPTER
                        && app.tts.is_active()
                        && app.tts.current_para() != Some(para_idx)
                    {
                        app.start_reader_tts_from_para(para_idx, cx);
                        return;
                    }
                    if let Some(b) = byte_idx {
                        app.reader_selecting = true;
                        app.reader_selection = Some(ReaderSelection {
                            chapter_idx,
                            para_idx,
                            text_start: byte_offset,
                            anchor_byte: b,
                            focus_byte: b,
                            text: String::new(),
                        });
                    } else {
                        app.reader_selection = None;
                    }
                    cx.notify();
                });
            }
        });
    }
}
