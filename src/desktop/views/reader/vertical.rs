//! Vertical text: columns, glyphs and the page element.

use super::*;

#[derive(Clone)]
pub(super) struct VCellBase {
    pub(super) para_idx: usize,
    pub(super) byte_off: Option<usize>,
    pub(super) ch: char,
    pub(super) mark: Option<Status>,
    /// Where the cell starts down its column, and its length, in cells
    /// (`row_step`): a grid (`pos` = index, `adv` = 1) for Chinese and Korean;
    /// Japanese compresses punctuation to half a cell and justifies columns.
    pub(super) pos: f32,
    pub(super) adv: f32,
    /// How far up the glyph moves, in cells: an opening bracket set in half a
    /// cell keeps its ink and drops its blank top half.
    pub(super) shift: f32,
    /// Tate-chu-yoko: these characters (from `byte_off`) side by side in this
    /// cell instead of `ch` alone.
    pub(super) tcy: Option<Arc<str>>,
    /// Part of a Latin run set sideways (turned a quarter clockwise, JLREQ
    /// 3.2.3 / CLREQ): `adv` is the letter's own advance, not a cell.
    pub(super) sideways: bool,
    /// Part of a spoiler translation paragraph (e.g. DuChinese English): blurred
    /// until clicked, then rendered in muted ink with zero layout shift.
    pub(super) spoiler: bool,
    /// A small picture in the text instead of a character.
    pub(super) picture: Option<Arc<VPicture>>,
}

/// A small picture in vertical text: its size in px, and which it is.
pub(super) struct VPicture {
    pub(super) size: (f32, f32),
    pub(super) image: Box<hanstat_reading_core::chapter::ReaderImage>,
}

/// Puts the `pictures` of a text, whose first character is at `start`, among its cells.
fn insert_pictures(
    body: &mut Vec<VCellBase>,
    para_idx: usize,
    pictures: &[crate::store::LinePicture],
    start: usize,
    typo: VerticalTypo,
) {
    let (em, step) = (f32::from(typo.em), f32::from(typo.col_step));
    for p in pictures.iter().rev() {
        let at = p.at.saturating_sub(start);
        let after = |c: &VCellBase| c.byte_off.is_some_and(|b| b >= at);
        let place = body.iter().position(after).unwrap_or(body.len());
        let mut cell = VCellBase::new(para_idx, None, '\u{3000}', None);
        cell.picture = Some(Arc::new(VPicture {
            size: p.px(em, step, em * 10.0, true),
            image: p.image.clone(),
        }));
        body.insert(place, cell);
    }
}

impl VCellBase {
    pub(super) fn new(
        para_idx: usize,
        byte_off: Option<usize>,
        ch: char,
        mark: Option<Status>,
    ) -> Self {
        VCellBase {
            para_idx,
            byte_off,
            ch,
            mark,
            pos: 0.0,
            adv: 1.0,
            shift: 0.0,
            tcy: None,
            sideways: false,
            spoiler: false,
            picture: None,
        }
    }

    /// This cell's box down the column: a full cell less the row gap, half
    /// of one, or a sideways letter's advance.
    pub(super) fn box_h(&self, row_step: f32, cell_h: f32) -> f32 {
        if self.sideways {
            (self.adv * row_step).max(1.0)
        } else {
            (self.adv * row_step - (row_step - cell_h)).max(2.0)
        }
    }
}

/// Marks whose blank half may be squeezed in vertical text: closing marks
/// (JLREQ cl-02, cl-06, cl-07), opening brackets (cl-01), and middle dots (cl-05).
/// How much each gives is measured from where the font's vertical form puts its ink
/// ([`measure_vertical`]): the corner of the cell for mainland and Japanese
/// fonts, symmetric two-sided for centered Taiwan `，。` and `・`.
pub(super) const V_CLOSE: &str = "、。，．」』）】〕〉》〙〗〟｠⦆”’］｝";

pub(super) const V_OPEN: &str = "「『（【〔〈《〘〖〝｟⦅“‘［｛";

pub(super) const V_CENTERED: &str = "・·";

/// `V_CLOSE.chars().count() + V_OPEN.chars().count() + V_CENTERED.chars().count()`.
pub(super) const V_SQUEEZE_LEN: usize = 38;

/// Maps desktop [`Lang`] to shared [`hanstat_reading_core::typeset::ScriptLang`].
pub(super) fn vertical_script_lang(lang: Lang) -> hanstat_reading_core::typeset::ScriptLang {
    match lang {
        Lang::Ja => hanstat_reading_core::typeset::ScriptLang::Ja,
        Lang::Ko => hanstat_reading_core::typeset::ScriptLang::Ko,
        _ => hanstat_reading_core::typeset::ScriptLang::ZhHans,
    }
}

/// The reader's typography settings that shape vertical columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VerticalTypo {
    pub(super) squeeze_punct: bool,
    pub(super) latin_gap: bool,
    pub(super) ko_breaks: crate::typography::KoBreaks,
    pub(super) ko_indent: hanstat_reading_core::typeset::KoIndent,
    pub(super) no_paragraph_indent: bool,
    /// Advances of `' '..='~'` in thousandths of a cell (`row_step`), for
    /// Latin set sideways.
    pub(super) latin_adv: [u16; 95],
    /// The squeezable blank `(left, right)` of each `V_CLOSE`, `V_OPEN`, then `V_CENTERED`
    /// mark's vertical form, in hundredths of a cell (0: none).
    pub(super) punct_room: [(u8, u8); V_SQUEEZE_LEN],
    /// The font size and the distance between columns, px: how many an image takes.
    pub(super) em: u16,
    pub(super) col_step: u16,
}

/// The size of an image in vertical text: as in horizontal, but it leaves room for
/// some columns unless the book wants all of the page for it.
fn vertical_image_size(
    block: &ChapterBlock,
    natural: (f32, f32),
    em: f32,
    max_w: f32,
    page_h: f32,
) -> (f32, f32) {
    let ChapterBlock::Image { fit_page, meta, .. } = block else {
        return (0.0, 0.0);
    };
    let meta = meta.as_deref();
    // The margins around it are above and below in vertical text.
    let (above, below) = crate::reader_state::image_insets(meta, page_h, em);
    let by_book = *fit_page || meta.is_some_and(|m| m.width > 0.0 || m.width_pct > 0.0);
    let max_w = if by_book { max_w } else { max_w * 0.68 };
    let (w, h) = crate::reader_state::image_box(natural, *fit_page, meta, max_w, 0.0, page_h, em);
    let fit = ((page_h - above - below) / h.max(1.0)).min(1.0);
    (w * fit, h * fit)
}

impl Default for VerticalTypo {
    fn default() -> Self {
        let mut punct_room = [(0u8, 0u8); V_SQUEEZE_LEN];
        let close_n = V_CLOSE.chars().count();
        let open_n = V_OPEN.chars().count();
        for r in &mut punct_room[..close_n] {
            *r = (0, 50);
        }
        for r in &mut punct_room[close_n..close_n + open_n] {
            *r = (50, 0);
        }
        for r in &mut punct_room[close_n + open_n..] {
            *r = (25, 25);
        }
        Self {
            em: 20,
            col_step: 36,
            squeeze_punct: true,
            latin_gap: true,
            ko_breaks: crate::typography::KoBreaks::Auto,
            ko_indent: hanstat_reading_core::typeset::KoIndent::None,
            no_paragraph_indent: false,
            latin_adv: [500; 95],
            punct_room,
        }
    }
}

impl VerticalTypo {
    /// The reader's settings, with the font's measures from [`measure_vertical`].
    pub(super) fn of(app: &YeduApp) -> Self {
        let def = Self::default();
        let (latin_adv, punct_room) = VERTICAL_MEASURES.with(|c| {
            c.borrow()
                .as_ref()
                .map_or((def.latin_adv, def.punct_room), |(_, a, p)| (*a, *p))
        });
        Self {
            em: app.reader_font_size.round() as u16,
            col_step: {
                let (cell_w, _, _, gap) =
                    VerticalPageElement::cell_metrics(app.reader_font_size, app.reader_line_height);
                (cell_w + gap).max(16.0).round() as u16
            },
            squeeze_punct: app.reader_prefs.squeeze_punct,
            latin_gap: app.reader_prefs.latin_gap,
            ko_breaks: app.reader_prefs.ko_breaks,
            ko_indent: app.reader_prefs.ko_indent,
            no_paragraph_indent: app.reader_prefs.no_paragraph_indent,
            latin_adv,
            punct_room,
        }
    }

    /// A sideways letter's advance in cells.
    pub(super) fn latin(&self, ch: char) -> f32 {
        let cp = ch as usize;
        if (0x20..=0x7E).contains(&cp) {
            f32::from(self.latin_adv[cp - 0x20]) / 1000.0
        } else if ch.is_alphanumeric() {
            // Non-ASCII rotated Latin/Greek/Cyrillic (e.g. `é`, `ō`, `α`, `Я`): approximate lowercase advance.
            f32::from(self.latin_adv[b'n' as usize - 0x20]) / 1000.0
        } else {
            // Rotated symbols/dashes (`–`, `→`, `≤`, `«`, `－`, `＝`).
            0.85
        }
    }

    /// A mark's squeezable blank(s) in cells.
    pub(super) fn punct(&self, ch: char) -> hanstat_reading_core::typeset::PunctClass {
        let close_n = V_CLOSE.chars().count();
        let open_n = V_OPEN.chars().count();
        let idx = if let Some(i) = V_CLOSE.chars().position(|c| c == ch) {
            i
        } else if let Some(i) = V_OPEN.chars().position(|c| c == ch) {
            close_n + i
        } else {
            let i = V_CENTERED.chars().position(|c| c == ch)?;
            close_n + open_n + i
        };
        let (l, r) = self.punct_room[idx];
        (l > 0 || r > 0).then(|| hanstat_reading_core::typeset::PunctRoom {
            left: f32::from(l) / 100.0,
            right: f32::from(r) / 100.0,
        })
    }
}

/// The last measured font: (family, weight, size × 10, language), Latin
/// advances and mark blanks.
pub(super) type VerticalMeasures = (
    (SharedString, u16, u32, Lang),
    [u16; 95],
    [(u8, u8); V_SQUEEZE_LEN],
);

thread_local! {
    pub(super) static VERTICAL_MEASURES: RefCell<Option<VerticalMeasures>> = const { RefCell::new(None) };
}

/// The runs vertical pages shape `text` with: the reader font and the
/// language's CJK fallbacks, with the font's vertical alternates (`vert`:
/// 、。， in the corner the font's region puts them, ー and 〜 turned, small
/// kana moved up) except on the presentation forms [`vertical_punct`]
/// already turned (﹁︵︱︙): they are vertical glyphs, and `vert` is only
/// for the horizontal ones.
pub(super) fn vertical_text_runs(
    text: &str,
    family: &SharedString,
    weight: FontWeight,
    script: hanstat_reading_core::typeset::ScriptLang,
) -> Vec<gpui::TextRun> {
    let presentation = |c: char| ('\u{FE10}'..='\u{FE4F}').contains(&c);
    let mut runs: Vec<gpui::TextRun> = Vec::new();
    let mut last = None;
    for c in text.chars() {
        let p = presentation(c);
        match runs.last_mut() {
            Some(run) if last == Some(p) => run.len += c.len_utf8(),
            _ => {
                let mut f = font(family.clone());
                f.weight = weight;
                f.fallbacks = Some(crate::icons::cjk_fallbacks_for(script));
                if !p {
                    f.features = gpui::FontFeatures(std::sync::Arc::new(vec![("vert".into(), 1)]));
                }
                runs.push(gpui::TextRun {
                    len: c.len_utf8(),
                    font: f,
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
            }
        }
        last = Some(p);
    }
    runs
}

/// Measures the reader font for vertical pages, once per font and size: the
/// advances of `' '..='~'` (Latin set sideways) and the blank each squeezable
/// mark's vertical form leaves, placed in its cell as the page paints it.
pub(super) fn measure_vertical(
    family: &SharedString,
    weight: FontWeight,
    font_size: f32,
    row_step: f32,
    lang: Lang,
    window: &Window,
) {
    let key = (
        family.clone(),
        weight.0.round() as u16,
        (font_size * 10.0).round() as u32,
        lang,
    );
    if VERTICAL_MEASURES.with(|c| c.borrow().as_ref().is_some_and(|(k, _, _)| *k == key)) {
        return;
    }
    let row_step = row_step.max(1.0);
    let mut f = font(family.clone());
    f.weight = weight;
    let ts = window.text_system();
    let id = ts.resolve_font(&f);
    let mut latin = [500u16; 95];
    for (i, slot) in latin.iter_mut().enumerate() {
        let ch = char::from(0x20 + i as u8);
        if let Ok(a) = ts.advance(id, px(font_size), ch) {
            *slot = ((f32::from(a.width) / row_step) * 1000.0).round() as u16;
        }
    }

    // The marks shaped as the page shapes them, one run each.
    let close_n = V_CLOSE.chars().count();
    let open_n = V_OPEN.chars().count();
    let marks: Vec<char> = V_CLOSE
        .chars()
        .chain(V_OPEN.chars())
        .chain(V_CENTERED.chars())
        .collect();
    let text: String = marks.iter().map(|&c| vertical_punct_for(c, lang)).collect();
    let runs = vertical_text_runs(&text, family, weight, vertical_script_lang(lang));
    let shaped = ts.shape_line(SharedString::from(text.clone()), px(font_size), &runs, None);
    // Ink extent (top, bottom) per mark, y down from the baseline.
    let starts: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    let mut ink = vec![(f32::INFINITY, f32::NEG_INFINITY); marks.len()];
    for r in &shaped.runs {
        for g in &r.glyphs {
            let k = starts.partition_point(|&b| b <= g.index).saturating_sub(1);
            if let Ok(b) = ts.glyph_typographic_bounds(r.font_id, px(font_size), g.id) {
                let gy = f32::from(g.position.y);
                let top = gy - f32::from(b.origin.y + b.size.height);
                let bottom = gy - f32::from(b.origin.y);
                ink[k].0 = ink[k].0.min(top);
                ink[k].1 = ink[k].1.max(bottom);
            }
        }
    }
    // As painted: a full cell `row_step - 2` high, the line box centred in it.
    let ascent = f32::from(shaped.ascent);
    let descent = f32::from(shaped.descent);
    let baseline = ((row_step - 2.0).max(2.0) - ascent - descent) * 0.5 + ascent;
    let mut rooms = [(0u8, 0u8); V_SQUEEZE_LEN];
    for (k, room) in rooms.iter_mut().enumerate() {
        let (top, bottom) = ink[k];
        if !top.is_finite() {
            continue;
        }
        let (top, bottom) = ((baseline + top) / row_step, (baseline + bottom) / row_step);
        if k >= close_n + open_n {
            // Centered mark (`・`, `·`)
            let l = top.max(0.0);
            let r = (1.0 - bottom).max(0.0);
            if l >= 0.18 && r >= 0.18 && (bottom - top) <= 0.64 {
                *room = (
                    (l.min(0.25) * 100.0).round() as u8,
                    (r.min(0.25) * 100.0).round() as u8,
                );
            }
        } else if k >= close_n {
            // Opening bracket
            if top >= 0.42 {
                let b = top.min(0.5);
                if b > 0.2 {
                    *room = ((b * 100.0).round() as u8, 0);
                }
            }
        } else if bottom <= 0.58 {
            // Closing mark
            let b = (1.0 - bottom).min(0.5);
            if b > 0.2 {
                *room = (0, (b * 100.0).round() as u8);
            }
        } else if matches!(marks[k], '，' | '。' | '、') {
            // Centered Traditional `，。、`: symmetric two-sided 0.25 em blanks.
            let l = top.max(0.0);
            let r = (1.0 - bottom).max(0.0);
            if l >= 0.18 && r >= 0.18 && (bottom - top) <= 0.64 {
                *room = (
                    (l.min(0.25) * 100.0).round() as u8,
                    (r.min(0.25) * 100.0).round() as u8,
                );
            }
        }
    }
    VERTICAL_MEASURES.with(|c| *c.borrow_mut() = Some((key, latin, rooms)));
}

/// Sets one paragraph's cells into columns `cap` cells long with the shared
/// composer (`hanstat_reading_core::typeset`, as horizontal text and Android):
/// kinsoku, optimal breaks, adjacent punctuation set in half a cell (JLREQ
/// 3.1.4), an opening bracket heading a turned column drops its blank half
/// (天付き), columns justified to the foot but the last, `keep` cell ranges
/// (ruby bases) unbroken. The first column starts `hang` cells from the
/// others (negative: hanging); every column starts `lead` cells down.
#[allow(clippy::too_many_arguments)]
pub(super) fn compose_columns(
    body: &[VCellBase],
    cap: f32,
    hang: f32,
    lead: f32,
    align: ParaAlign,
    lang: Lang,
    typo: VerticalTypo,
    keep: &[Range<usize>],
) -> Vec<Vec<VCellBase>> {
    let korean = lang.is_ko();
    use hanstat_reading_core::typeset as ts;
    // Cells in hundredths, so the composer's pixel tolerances stay small.
    const U: f32 = 100.0;
    let squeeze = typo.squeeze_punct;
    let cells: Vec<ts::Cell> = body
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            let fullwidth_decimal_dot = !c.sideways
                && c.ch == '．'
                && idx > 0
                && idx + 1 < body.len()
                && ('０'..='９').contains(&body[idx - 1].ch)
                && ('０'..='９').contains(&body[idx + 1].ch);
            ts::Cell {
                // Upright cells (tate-chu-yoko, a lone letter) break and space
                // as ideographs.
                ch: if c.picture.is_some() {
                    ts::OBJECT
                } else if c.tcy.is_some() || (!c.sideways && c.ch.is_ascii_alphanumeric()) {
                    '一'
                } else {
                    c.ch
                },
                w: if let Some(p) = &c.picture {
                    let em = f32::from(typo.em);
                    let row_step = VerticalPageElement::cell_metrics(em, 1.0).2;
                    (p.size.1 + 2.0 * em * super::measure::PICTURE_PAD) / row_step * U
                } else if c.sideways {
                    typo.latin(c.ch) * U
                } else if c.tcy.is_none() && c.ch == ' ' {
                    // Quarter-em ASCII space in vertical mode (CLREQ §2.1.3 / §6.3.3).
                    0.25 * U
                } else if fullwidth_decimal_dot {
                    0.65 * U
                } else if c.tcy.is_none() && matches!(c.ch, '—' | '―' | '─') {
                    // Seamless vertical dash joining: `row_step ≈ 1.16 * fs`, so 0.86 cells ≈ 1.00em
                    // lets consecutive `——` / `――` touch without a hairline gap.
                    0.86 * U
                } else {
                    U
                },
                em: U,
                punct: (squeeze && c.tcy.is_none() && !c.sideways && !fullwidth_decimal_dot)
                    .then(|| {
                        typo.punct(c.ch).map(|r| ts::PunctRoom {
                            left: r.left * U,
                            right: r.right * U,
                        })
                    })
                    .flatten(),
            }
        })
        .collect();
    let out = ts::compose(
        &cells,
        cap * U,
        hang.max(-lead) * U,
        U,
        ts::Opts {
            korean: korean.then_some(typo.ko_breaks),
            japanese: lang.is_ja(),
            latin: None,
            squeeze_punct: squeeze,
            // A quarter cell between ideographs and sideways Latin.
            latin_gap: typo.latin_gap,
            justify: true,
            align: match align {
                ParaAlign::Start => ts::Align::Start,
                ParaAlign::Center => ts::Align::Center,
                ParaAlign::End => ts::Align::End,
            },
        },
        keep,
    );
    out.lines
        .iter()
        .map(|line| {
            (line.start..line.end)
                .map(|i| {
                    let fit = &out.fits[i];
                    let mut c = body[i].clone();
                    c.pos = lead + (fit.x + fit.sq_l) / U;
                    c.adv = (cells[i].w - fit.sq_l - fit.sq_r) / U;
                    c.shift = fit.sq_l / U;
                    c
                })
                .collect()
        })
        .collect()
}

/// A paragraph's cells for vertical setting: runs set across (the book's
/// own `text-combine-upright`, then the shared rule's short numbers and `!?`)
/// merged into one upright cell, Latin runs marked sideways
/// (`typeset::vertical_runs`, as on Android).
pub(super) fn upright_and_sideways(
    raw: Vec<VCellBase>,
    para: &str,
    book_tcy: &[Range<usize>],
) -> Vec<VCellBase> {
    use hanstat_reading_core::typeset::{VerticalRun, vertical_runs};
    let tcy = tcy_runs(para, book_tcy);
    let chars: Vec<char> = para.chars().collect();
    let bytes: Vec<usize> = para.char_indices().map(|(b, _)| b).collect();
    let byte_at = |i: usize| bytes.get(i).copied().unwrap_or(para.len());
    let sideways: Vec<Range<usize>> = vertical_runs(&chars)
        .into_iter()
        .filter(|(_, k)| *k == VerticalRun::Sideways)
        .map(|(r, _)| byte_at(r.start)..byte_at(r.end))
        .filter(|r| !tcy.iter().any(|t| t.start < r.end && r.start < t.end))
        .collect();
    let mut body = Vec::with_capacity(raw.len());
    let mut k = 0;
    while k < raw.len() {
        let b = raw[k].byte_off.unwrap_or(0);
        if let Some(r) = tcy.iter().find(|r| r.start == b) {
            let mut cell = raw[k].clone();
            cell.tcy = Some(Arc::from(&para[r.start..r.end]));
            while k < raw.len() && raw[k].byte_off.is_some_and(|o| o < r.end) {
                k += 1;
            }
            body.push(cell);
        } else {
            let mut cell = raw[k].clone();
            let full_width = matches!(cell.ch, '\u{ff01}'..='\u{ff60}');
            cell.sideways = !full_width
                && raw[k]
                    .byte_off
                    .is_some_and(|b| sideways.iter().any(|r| r.start <= b && b < r.end));
            body.push(cell);
            k += 1;
        }
    }
    body
}

/// Tate-chu-yoko runs of a paragraph (byte ranges): the book's own
/// (`text-combine-upright`, 縦中横, up to four characters), then the shared
/// rule's (`typeset::vertical_runs`: two half-width digits, or `!?`).
pub(super) fn tcy_runs(text: &str, book: &[Range<usize>]) -> Vec<Range<usize>> {
    use hanstat_reading_core::typeset::{VerticalRun, vertical_runs};
    let mut out: Vec<Range<usize>> = book
        .iter()
        .filter(|r| {
            text.get(r.start..r.end)
                .is_some_and(|t| t.chars().count() <= 4)
        })
        .cloned()
        .collect();
    let chars: Vec<char> = text.chars().collect();
    let bytes: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    let byte_at = |i: usize| bytes.get(i).copied().unwrap_or(text.len());
    for (r, kind) in vertical_runs(&chars) {
        let (start, end) = (byte_at(r.start), byte_at(r.end));
        if kind == VerticalRun::Across && !out.iter().any(|o| o.start < end && start < o.end) {
            out.push(start..end);
        }
    }
    out.sort_by_key(|r| r.start);
    out
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct VerticalCacheKey {
    pub(super) book_id: String,
    pub(super) ch_idx: usize,
    pub(super) col_chars: usize,
    pub(super) cols_per_page: usize,
    pub(super) highlight_mode: u8,
    pub(super) lang: Lang,
    pub(super) knowledge_len: usize,
    pub(super) user_names_len: usize,
    pub(super) match_forms: bool,
    pub(super) word_mark_rev: u64,
    pub(super) typo: VerticalTypo,
}

pub(super) type VerticalColsCacheEntry = (VerticalCacheKey, Arc<Vec<Vec<VCellBase>>>);

thread_local! {
    pub(super) static VERTICAL_COLS_CACHE: std::cell::RefCell<Option<VerticalColsCacheEntry>> =
        const { std::cell::RefCell::new(None) };
}

/// The width left of the last of `cols` columns on a vertical page of
/// `cols_per_page`, when the End of Book card fits there.
pub(super) fn vertical_end_room(cols: usize, cols_per_page: usize, col_step: f32) -> Option<f32> {
    let used = match cols % cols_per_page.max(1) {
        0 if cols > 0 => cols_per_page,
        n => n,
    };
    let room = cols_per_page.saturating_sub(used) as f32 * col_step;
    (room >= 300.0).then_some(room)
}

/// The `para_idx` of a heading's cells in vertical pages: no paragraph, so
/// nothing to look up or highlight.
pub(super) const VERT_HEADING: usize = usize::MAX;

pub(super) const VERT_RULE: usize = usize::MAX - 1;

pub(super) const VERT_IMAGE: usize = usize::MAX - 2;

#[allow(clippy::too_many_arguments)]
pub(super) fn cached_vertical_columns(
    book_id: &str,
    ch_idx: usize,
    chapter: &crate::store::ChapterView,
    col_chars: usize,
    cols_per_page: usize,
    knowledge: Option<&hanstat::anki::Knowledge>,
    user_names: &std::collections::HashSet<String>,
    highlight_mode: WordHighlightMode,
    lang: Lang,
    match_forms: bool,
    typo: VerticalTypo,
) -> Arc<Vec<Vec<VCellBase>>> {
    let mode_u8 = match highlight_mode {
        WordHighlightMode::Off => 0,
        WordHighlightMode::UnknownOnly => 1,
        WordHighlightMode::ByAnkiStatus => 2,
    };
    let key = VerticalCacheKey {
        book_id: book_id.to_owned(),
        ch_idx,
        col_chars,
        cols_per_page,
        highlight_mode: mode_u8,
        lang,
        knowledge_len: knowledge.map_or(0, |k| k.words.len()),
        user_names_len: user_names.len(),
        match_forms,
        word_mark_rev: crate::reader_state::word_mark_cache_rev(),
        typo,
    };
    if let Some(hit) = VERTICAL_COLS_CACHE.with(|c| {
        c.borrow()
            .as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| Arc::clone(v))
    }) {
        return hit;
    }

    let blank = |para_idx: usize| VCellBase::new(para_idx, None, '\u{3000}', None);
    // One paragraph's cells, word marks included (skipped for spoiler translations).
    let para_cells = |p_idx: usize, para: &str, is_spoiler: bool| -> Vec<VCellBase> {
        let marks = if !is_spoiler && let Some(k) = knowledge {
            // Word marks follow the book's own text (the 简/繁 switch keeps byte offsets).
            compute_word_marks(
                chapter.original_text(p_idx, 0, para),
                k,
                user_names,
                highlight_mode,
                lang,
                match_forms,
            )
        } else {
            Arc::new(Vec::new())
        };
        let mut out = Vec::with_capacity(para.len() / 3 + 2);
        let mut mark_cursor = 0usize;
        for (boff, ch) in para.char_indices() {
            while mark_cursor < marks.len() && marks[mark_cursor].byte_range.end <= boff {
                mark_cursor += 1;
            }
            let mark = marks
                .get(mark_cursor)
                .filter(|m| boff >= m.byte_range.start && boff < m.byte_range.end)
                .map(|m| m.status);
            let mut cell = VCellBase::new(p_idx, Some(boff), ch, mark);
            cell.spoiler = is_spoiler;
            out.push(cell);
        }
        // CSS `text-transform`, letter for letter.
        for span in &chapter.layout_of(p_idx).css_spans {
            let Some(own) = para
                .get(span.bytes.clone())
                .filter(|_| span.text_transform != 0 && !is_spoiler)
            else {
                continue;
            };
            let shown =
                hanstat_reading_core::chapter::apply_text_transform(own, span.text_transform);
            if shown.chars().count() == own.chars().count() {
                let first = para[..span.bytes.start].chars().count();
                for (cell, ch) in out[first..].iter_mut().zip(shown.chars()) {
                    cell.ch = ch;
                }
            }
        }
        out
    };

    // Unified vertical layout across all languages (JA, ZH, KO): walks `chapter.blocks`
    // so Chinese & Korean also keep headings, page breaks, alignment, margins, exact
    // indents (no 4 em ZH double-indent or 2 em KO indent), word-break, and ruby `keep`.
    let mut all_columns: Vec<Vec<VCellBase>> = Vec::new();
    let per_page = cols_per_page.max(1);
    let to_page_start = |cols: &mut Vec<Vec<VCellBase>>| {
        while !cols.len().is_multiple_of(per_page) {
            cols.push(Vec::new());
        }
    };
    // The cells of a table one after the other. An image is found again by its number here.
    let leaves = chapter.blocks.iter().enumerate().flat_map(|(bi, b)| {
        chapter
            .leaves_of(b)
            .enumerate()
            .map(move |(k, b)| (bi, k == 0, b))
    });
    for (leaf, (bi, begins, blk)) in leaves.enumerate() {
        if begins && !all_columns.is_empty() && chapter.page_breaks.binary_search(&bi).is_ok() {
            to_page_start(&mut all_columns);
        }
        match blk {
            ChapterBlock::Heading {
                text,
                start_em,
                pictures,
                ..
            } => {
                let lead = text.len() - text.trim_start().len();
                let text = text.trim();
                if text.is_empty() {
                    continue;
                }
                let down = if *start_em > 0.0 {
                    (start_em.round() as usize).min(col_chars / 2)
                } else {
                    3
                };
                if !all_columns.len().is_multiple_of(per_page) {
                    all_columns.push(Vec::new());
                }
                let raw: Vec<VCellBase> = text
                    .char_indices()
                    .filter(|&(_, ch)| ch != '\n')
                    .map(|(boff, ch)| VCellBase::new(VERT_HEADING, Some(boff), ch, None))
                    .collect();
                let mut body = upright_and_sideways(raw, text, &[]);
                insert_pictures(&mut body, VERT_HEADING, pictures, lead, typo);
                let cap = col_chars.saturating_sub(down).max(4) as f32;
                let mut h_cols = compose_columns(
                    &body,
                    cap,
                    0.0,
                    down as f32,
                    ParaAlign::Start,
                    lang,
                    typo,
                    &[],
                );
                for col in &mut h_cols {
                    for c in col.iter_mut() {
                        c.byte_off = None;
                    }
                    let mut padded: Vec<VCellBase> = (0..down)
                        .map(|i| {
                            let mut b = blank(VERT_HEADING);
                            b.pos = i as f32;
                            b
                        })
                        .collect();
                    padded.append(col);
                    *col = padded;
                }
                // CLREQ §7.1.3: never orphan a heading at the end of a vertical page;
                // ensure room for the heading, spacer column, and at least one body column.
                let used_on_page = all_columns.len() % per_page;
                if used_on_page > 0 && used_on_page + h_cols.len() + 2 > per_page {
                    to_page_start(&mut all_columns);
                }
                all_columns.extend(h_cols);
                all_columns.push(Vec::new());
            }
            ChapterBlock::Paragraph {
                para_idx, spoiler, ..
            } => {
                let Some(para) = chapter.paragraphs.get(*para_idx) else {
                    continue;
                };
                let lay = chapter.layout_of(*para_idx);
                // Block-start divider border (e.g. `.note { border-top: 1px solid }`):
                // emit a vertical rule column when not already at page start or after a rule.
                if lay.border_top > 0.0
                    && !all_columns.len().is_multiple_of(per_page)
                    && all_columns
                        .last()
                        .and_then(|c| c.first())
                        .is_none_or(|c| c.para_idx != VERT_RULE)
                {
                    let mut cell = VCellBase::new(VERT_RULE, Some(bi), '│', None);
                    cell.pos = 0.0;
                    all_columns.push(vec![cell]);
                }
                let indent_f = if *spoiler {
                    0.0
                } else {
                    let raw = match lang {
                        Lang::Ja => chapter.ja_indent_em(*para_idx),
                        Lang::Ko => chapter.ko_indent_em(*para_idx, typo.ko_indent),
                        Lang::Zh => chapter.zh_indent_em(*para_idx),
                        l if l.is_latin() => lay.indent_em,
                        _ => lay.indent_em,
                    };
                    if typo.no_paragraph_indent && raw > 0.0 {
                        0.0
                    } else {
                        raw
                    }
                };
                let indent = indent_f.round() as isize;
                let start = lay.start_em.round().max(0.0) as usize;
                let end = lay.end_em.round().max(0.0) as usize;
                let cap = col_chars.saturating_sub(start + end).max(4) as f32;
                let mut body: Vec<VCellBase> = (0..indent.max(0))
                    .map(|_| {
                        let mut b = blank(*para_idx);
                        b.spoiler = *spoiler;
                        b
                    })
                    .collect();
                body.extend(upright_and_sideways(
                    para_cells(*para_idx, para, *spoiler),
                    para,
                    &lay.tcy,
                ));
                if !*spoiler {
                    insert_pictures(&mut body, *para_idx, &lay.pictures, 0, typo);
                }
                // Ruby bases of more than one cell stay in one column (JLREQ §3.3.6;
                // jukugo-ruby / long bases split per §3.3.7 when longer than half a column).
                let mut keep: Vec<Range<usize>> = lay
                    .ruby
                    .iter()
                    .filter_map(|r| {
                        let inside = |c: &VCellBase| {
                            c.byte_off
                                .is_some_and(|b| r.bytes.start <= b && b < r.bytes.end)
                        };
                        let s = body.iter().position(inside)?;
                        let e = s + body[s..].iter().take_while(|c| inside(c)).count();
                        (e - s > 1).then_some(s..e)
                    })
                    .collect();
                // Keep sup/sub attached to its preceding base cell (KLREQ §7.1.4 #6).
                for sp in lay.css_spans.iter().filter(|s| s.valign != 0) {
                    if let Some(s) = body.iter().position(|c| {
                        c.byte_off
                            .is_some_and(|b| sp.bytes.start <= b && b < sp.bytes.end)
                    }) {
                        let e = s + body[s..]
                            .iter()
                            .take_while(|c| {
                                c.byte_off
                                    .is_some_and(|b| sp.bytes.start <= b && b < sp.bytes.end)
                            })
                            .count();
                        let bind_s = s.saturating_sub(1);
                        if e - bind_s > 1 {
                            keep.push(bind_s..e);
                        }
                    }
                }
                let para_typo = match lay.word_break {
                    Some(hanstat_reading_core::style::WordBreak::KeepAll) => VerticalTypo {
                        ko_breaks: crate::typography::KoBreaks::Words,
                        ..typo
                    },
                    Some(hanstat_reading_core::style::WordBreak::BreakAll) => VerticalTypo {
                        ko_breaks: crate::typography::KoBreaks::Syllables,
                        ..typo
                    },
                    _ => typo,
                };
                let mut rest = compose_columns(
                    &body,
                    cap,
                    indent.min(0) as f32,
                    start as f32,
                    lay.align,
                    lang,
                    para_typo,
                    &keep,
                );
                // No column of it alone on a page, unless the page has only a few (CLREQ §7.1.2).
                let mut first = true;
                while per_page >= 4 && !rest.is_empty() {
                    let used = all_columns.len() % per_page;
                    let n = hanstat_reading_core::typeset::lines_for_page(
                        &vec![false; rest.len()],
                        per_page - used,
                        first,
                        0,
                        used == 0,
                    );
                    all_columns.extend(rest.drain(..n));
                    first &= n == 0;
                    if !rest.is_empty() {
                        to_page_start(&mut all_columns);
                    }
                }
                all_columns.extend(rest);
            }
            ChapterBlock::Rule => {
                // Dedicated vertical divider column (block index stored in `byte_off`).
                let mut cell = VCellBase::new(VERT_RULE, Some(bi), '│', None);
                cell.pos = 0.0;
                all_columns.push(vec![cell]);
            }
            ChapterBlock::Image { fit_page, size, .. } => {
                // Reserve a clean column span (or whole page for full-page illustrations)
                // with a marker cell storing block index `bi` in `byte_off`.
                let span_cols = if *fit_page {
                    to_page_start(&mut all_columns);
                    per_page
                } else {
                    let (em, step) = (f32::from(typo.em), f32::from(typo.col_step).max(1.0));
                    let gap = (step - em - 4.0).max(0.0);
                    let max_w = per_page as f32 * step - gap;
                    let natural = size.unwrap_or((max_w * 0.5, max_w * 0.5));
                    let page_h = col_chars as f32 * em * 1.12;
                    let (w, _) = vertical_image_size(blk, natural, em, max_w, page_h);
                    (((w + gap) / step).ceil() as usize).clamp(1, per_page)
                };
                if !*fit_page && !all_columns.is_empty() {
                    let rem = per_page - (all_columns.len() % per_page);
                    if rem < span_cols {
                        to_page_start(&mut all_columns);
                    }
                }
                let mut marker = VCellBase::new(VERT_IMAGE, Some(leaf), '□', None);
                marker.pos = span_cols as f32; // stash allocated column span in `pos`
                all_columns.push(vec![marker]);
                for _ in 1..span_cols {
                    all_columns.push(Vec::new());
                }
            }
            ChapterBlock::Table(_) => {}
        }
    }

    let arc = Arc::new(all_columns);
    VERTICAL_COLS_CACHE.with(|c| {
        *c.borrow_mut() = Some((key, Arc::clone(&arc)));
    });
    arc
}

pub(super) fn vertical_punct_for(ch: char, lang: Lang) -> char {
    hanstat_reading_core::typeset::vertical_punct_form_for(ch, vertical_script_lang(lang), false)
        .unwrap_or(ch)
}

#[derive(Clone)]
pub(super) struct VertGlyphData {
    pub(super) width: f32,
    pub(super) ascent: f32,
    pub(super) descent: f32,
    /// True when the glyph must be drawn rotated 90° clockwise (UAX #50 `R` or `Tr` fallback
    /// when the font has no OpenType `vert` substitution and no presentation form).
    pub(super) rotate_cw: bool,
    pub(super) glyphs: Vec<(gpui::FontId, gpui::GlyphId, f32, f32, bool)>,
}

/// Character, sideways flag, family, size, weight, script language (cjk fallbacks and `vert`).
pub(super) type VertGlyphKey = (
    char,
    bool,
    SharedString,
    u32,
    u16,
    hanstat_reading_core::typeset::ScriptLang,
);

thread_local! {
    pub(super) static VERTICAL_GLYPH_CACHE: std::cell::RefCell<std::collections::HashMap<VertGlyphKey, VertGlyphData>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub(super) type ShapedVertGlyph = (gpui::FontId, gpui::GlyphId, f32, f32, bool);

pub(super) type ShapedVertMetrics = (f32, f32, f32, Vec<ShapedVertGlyph>);

pub(super) fn shape_single_vert_char(
    ch: char,
    use_vert: bool,
    font_family: &SharedString,
    font_weight: FontWeight,
    font_size: Pixels,
    script: hanstat_reading_core::typeset::ScriptLang,
    window: &mut Window,
) -> ShapedVertMetrics {
    let mut f = font(font_family.clone());
    f.weight = font_weight;
    f.fallbacks = Some(crate::icons::cjk_fallbacks_for(script));
    if use_vert {
        f.features = gpui::FontFeatures(std::sync::Arc::new(vec![("vert".into(), 1)]));
    }
    let s = if ch == '\n' || ch == '\r' {
        " ".to_owned()
    } else {
        ch.to_string()
    };
    let run = gpui::TextRun {
        len: s.len(),
        font: f,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(SharedString::from(s), font_size, &[run], None);
    let mut min_x = f32::INFINITY;
    let mut glyphs = Vec::new();
    for r in &shaped.runs {
        for g in &r.glyphs {
            let gx = f32::from(g.position.x);
            let gy = f32::from(g.position.y);
            if gx < min_x {
                min_x = gx;
            }
            glyphs.push((r.font_id, g.id, gx, gy, g.is_emoji));
        }
    }
    let base_x = if min_x.is_finite() { min_x } else { 0.0 };
    for g in &mut glyphs {
        g.2 -= base_x;
    }
    let w = (f32::from(shaped.width) - base_x).max(0.0);
    (
        w,
        f32::from(shaped.ascent),
        f32::from(shaped.descent),
        glyphs,
    )
}

pub(super) fn ensure_vertical_glyphs_cached(
    cols: &[Vec<VCellBase>],
    font_family: &SharedString,
    font_weight: FontWeight,
    font_size: Pixels,
    script: hanstat_reading_core::typeset::ScriptLang,
    window: &mut Window,
) {
    let fs_key = (f32::from(font_size) * 10.0).round() as u32;
    let fw_key = font_weight.0.round() as u16;
    let mut missing_plain: Vec<char> = Vec::new();
    let mut missing_sideways: Vec<char> = Vec::new();
    let mut missing_special: Vec<char> = Vec::new();
    let mut seen: std::collections::HashSet<(char, bool)> = std::collections::HashSet::new();

    let needs_uax50_probe = |ch: char| {
        let vo = hanstat_reading_core::uax50::vo(ch);
        vo.rotates_without_vert()
            || matches!(ch, '‘' | '’' | '“' | '”' | '—' | '―' | '…' | '‥' | '─')
    };

    VERTICAL_GLYPH_CACHE.with(|c| {
        let map = c.borrow();
        for col in cols {
            for cell in col {
                if cell.tcy.is_some() {
                    continue;
                }
                let key = (
                    cell.ch,
                    cell.sideways,
                    font_family.clone(),
                    fs_key,
                    fw_key,
                    script,
                );
                if !map.contains_key(&key) && seen.insert((cell.ch, cell.sideways)) {
                    if cell.sideways {
                        missing_sideways.push(cell.ch);
                    } else if needs_uax50_probe(cell.ch) {
                        missing_special.push(cell.ch);
                    } else {
                        missing_plain.push(cell.ch);
                    }
                }
            }
        }
    });

    // 1. Batch-shape plain upright (`U` / `Tu`) characters with `vert=1` in one call.
    let mut insert_entries: Vec<(VertGlyphKey, VertGlyphData)> = Vec::new();
    if !missing_plain.is_empty() {
        let batch: String = missing_plain.iter().copied().collect();
        let runs = vertical_text_runs(&batch, font_family, font_weight, script);
        let shaped = window.text_system().shape_line(
            crate::typography::measurement_text(&SharedString::from(batch.clone())),
            font_size,
            &runs,
            None,
        );
        let ascent = f32::from(shaped.ascent);
        let descent = f32::from(shaped.descent);
        let byte_starts: Vec<(usize, char)> = batch.char_indices().collect();
        type VertGlyphRun = (gpui::FontId, gpui::GlyphId, f32, f32, bool);
        let mut per_char: Vec<(f32, f32, Vec<VertGlyphRun>)> =
            vec![(f32::INFINITY, 0.0, Vec::new()); byte_starts.len()];
        let mut ci = 0usize;
        for r in &shaped.runs {
            for g in &r.glyphs {
                while ci + 1 < byte_starts.len() && byte_starts[ci + 1].0 <= g.index {
                    ci += 1;
                }
                if ci < per_char.len() {
                    let gx = f32::from(g.position.x);
                    let gy = f32::from(g.position.y);
                    let entry = &mut per_char[ci];
                    if gx < entry.0 {
                        entry.0 = gx;
                    }
                    entry.2.push((r.font_id, g.id, gx, gy, g.is_emoji));
                }
            }
        }
        let total_w = f32::from(shaped.width);
        for i in 0..per_char.len() {
            let start_x = if per_char[i].0.is_finite() {
                per_char[i].0
            } else {
                0.0
            };
            let next_x = if i + 1 < per_char.len() && per_char[i + 1].0.is_finite() {
                per_char[i + 1].0
            } else {
                total_w
            };
            per_char[i].1 = (next_x - start_x).max(f32::from(font_size) * 0.5);
            for g in &mut per_char[i].2 {
                g.2 -= start_x;
            }
        }
        for (i, &(_, ch)) in byte_starts.iter().enumerate() {
            let (_, width, glyphs) = std::mem::replace(&mut per_char[i], (0.0, 0.0, Vec::new()));
            insert_entries.push((
                (ch, false, font_family.clone(), fs_key, fw_key, script),
                VertGlyphData {
                    width,
                    ascent,
                    descent,
                    rotate_cw: false,
                    glyphs,
                },
            ));
        }
    }

    // 2. Sideways (`vo=R`) characters: NEVER apply `vert` or presentation forms
    // (fixes invisible `()[]` and prevents double-rotation of ASCII punctuation!).
    for ch in missing_sideways {
        let (width, ascent, descent, glyphs) = shape_single_vert_char(
            ch,
            false,
            font_family,
            font_weight,
            font_size,
            script,
            window,
        );
        insert_entries.push((
            (ch, true, font_family.clone(), fs_key, fw_key, script),
            VertGlyphData {
                width,
                ascent,
                descent,
                rotate_cw: true,
                glyphs,
            },
        ));
    }

    // 3. UAX #50 `Tr` / `R` upright-slot characters (`ー`, `〜`, `「」`, `—`, `―`, `…`, `“”‘’`, `：`, `；`):
    // Prefer native OpenType `vert` first; if `vert` did not substitute the glyph (same glyph ID
    // as horizontal), fall back to `vertical_punct_form_for` (if non-tofu), else rotate 90° CW
    // per UAX #50 §3.1 Table 1!
    for ch in missing_special {
        let (hw, ha, hd, h_glyphs) = shape_single_vert_char(
            ch,
            false,
            font_family,
            font_weight,
            font_size,
            script,
            window,
        );
        let (vw, va, vd, v_glyphs) = shape_single_vert_char(
            ch,
            true,
            font_family,
            font_weight,
            font_size,
            script,
            window,
        );
        let vert_changed = !v_glyphs.is_empty()
            && (v_glyphs.len() != h_glyphs.len()
                || v_glyphs
                    .iter()
                    .zip(&h_glyphs)
                    .any(|(a, b)| a.0 != b.0 || a.1 != b.1));
        // For connecting dashes (`—`, `―`, `─`), skip gapped `︱` (`U+FE31`) and rotate 90° CW
        // when `vert` didn't substitute them so `——` / `――` join seamlessly end-to-end.
        let is_joining_dash = matches!(ch, '—' | '―' | '─');
        let data = if vert_changed {
            VertGlyphData {
                width: vw.max(f32::from(font_size) * 0.5),
                ascent: va,
                descent: vd,
                rotate_cw: false,
                glyphs: v_glyphs,
            }
        } else if !is_joining_dash
            && let Some(pf) =
                hanstat_reading_core::typeset::vertical_punct_form_for(ch, script, false)
        {
            let (pw, pa, pd, p_glyphs) = shape_single_vert_char(
                pf,
                false,
                font_family,
                font_weight,
                font_size,
                script,
                window,
            );
            let has_glyph = !p_glyphs.is_empty()
                && window
                    .text_system()
                    .typographic_bounds(p_glyphs[0].0, font_size, pf)
                    .is_ok();
            if has_glyph {
                VertGlyphData {
                    width: pw.max(f32::from(font_size) * 0.5),
                    ascent: pa,
                    descent: pd,
                    rotate_cw: false,
                    glyphs: p_glyphs,
                }
            } else {
                VertGlyphData {
                    width: hw.max(f32::from(font_size) * 0.5),
                    ascent: ha,
                    descent: hd,
                    rotate_cw: hanstat_reading_core::uax50::vo(ch).rotates_without_vert(),
                    glyphs: h_glyphs,
                }
            }
        } else {
            VertGlyphData {
                width: hw.max(f32::from(font_size) * 0.5),
                ascent: ha,
                descent: hd,
                rotate_cw: hanstat_reading_core::uax50::vo(ch).rotates_without_vert(),
                glyphs: h_glyphs,
            }
        };
        insert_entries.push((
            (ch, false, font_family.clone(), fs_key, fw_key, script),
            data,
        ));
    }

    if !insert_entries.is_empty() {
        VERTICAL_GLYPH_CACHE.with(|c| {
            let mut map = c.borrow_mut();
            if map.len() + insert_entries.len() > 8192 {
                map.clear();
            }
            for (k, v) in insert_entries {
                map.insert(k, v);
            }
        });
    }
}

pub(super) type SavedHighlightMap =
    Arc<std::collections::HashMap<usize, Vec<(String, Range<usize>)>>>;

pub(super) type ReaderImageMap =
    Arc<std::collections::HashMap<String, (Arc<gpui::RenderImage>, f32, f32)>>;

/// Custom single-element renderer for Vertical (`vertical-rl`) reader pages.
/// Paints all columns directly from cached glyph runs and performs O(1) coordinate hit-testing
/// instead of spawning ~900 individual character `div`s and ~1,800 mouse listeners per frame.
pub(super) struct VerticalPageElement {
    pub(super) entity: Entity<YeduApp>,
    pub(super) chapter_idx: usize,
    pub(super) all_columns: Arc<Vec<Vec<VCellBase>>>,
    pub(super) col_range: Range<usize>,
    pub(super) font_family: SharedString,
    pub(super) font_weight: FontWeight,
    pub(super) font_size: Pixels,
    pub(super) line_height: f32,
    pub(super) margin_scale: f32,
    pub(super) lang: Lang,
    pub(super) script_lang: hanstat_reading_core::typeset::ScriptLang,
    /// Each paragraph's ruby ([`crate::store::ChapterView::ruby_of`]).
    pub(super) ruby: Arc<Vec<Vec<RubySpan>>>,
    /// Each paragraph's emphasis marks.
    pub(super) emphasis: Arc<Vec<Vec<EmphasisSpan>>>,
    /// Each paragraph's inline EPUB CSS spans (color, background, underline, wavy, strike).
    pub(super) css_spans: Arc<Vec<Vec<StyledTextSpan>>>,
    /// Each paragraph's EPUB `<a href>` links.
    pub(super) links: Arc<Vec<Vec<ParaLink>>>,
    /// Inline saved passage highlights keyed by `para_idx` -> `[(passage_id, byte_range)]`.
    pub(super) saved_hl: SavedHighlightMap,
    pub(super) saved_bg: Hsla,
    pub(super) border_color: Hsla,
    pub(super) blocks: Arc<Vec<ChapterBlock>>,
    pub(super) images: ReaderImageMap,
    pub(super) book_id: String,
    /// Configured column capacity in cells (hanmen height for ruby clamping, JLREQ §3.3.8).
    pub(super) col_chars: usize,
    pub(super) page_rgb: u32,
    pub(super) blur_rgb: u32,
    pub(super) dark_theme: bool,
    /// Paragraph indices in `chapter_idx` whose spoiler translation is currently revealed.
    pub(super) revealed_spoilers: Arc<std::collections::HashSet<usize>>,
    pub(super) ink: Hsla,
    pub(super) secondary_ink: Hsla,
    pub(super) hl_bg: Hsla,
    pub(super) tts_sent_bg: Hsla,
    pub(super) tts_para_bg: Hsla,
    pub(super) tts_sent_hl: Option<(usize, Range<usize>)>,
    pub(super) tts_para_hl: Option<usize>,
    pub(super) search_bg: Hsla,
    pub(super) search_active_bg: Hsla,
    pub(super) search_hl: std::collections::HashMap<usize, Vec<Range<usize>>>,
    pub(super) search_active_hl: Option<(usize, Range<usize>)>,
    pub(super) search_rects: MatchRects,
    pub(super) word_colors: [Hsla; 5],
    pub(super) highlight_underline: bool,
    pub(super) highlight_by_anki: bool,
    pub(super) highlight_statuses: u8,
    pub(super) active_hl: Option<(usize, Vec<Range<usize>>)>,
    pub(super) modifier: LookupModifier,
    pub(super) hover_targets: ReaderModifierLookupTargets,
}

impl VerticalPageElement {
    pub(super) fn pads(margin_scale: f32) -> (f32, f32) {
        let m = margin_scale.clamp(0.6, 1.6);
        ((40.0 * m).round(), (22.0 * m).round())
    }

    pub(super) fn cell_metrics(font_size: f32, line_height: f32) -> (f32, f32, f32, f32) {
        let cell_w = font_size + 4.0;
        let cell_h = font_size * 1.08;
        let row_step = cell_h + 2.0;
        let col_gap = (font_size * (line_height - 1.05).clamp(0.35, 1.55)).max(8.0);
        (cell_w, cell_h, row_step, col_gap)
    }

    pub(super) fn hit_test(
        all_columns: &[Vec<VCellBase>],
        col_range: &Range<usize>,
        bounds: Bounds<Pixels>,
        pos: gpui::Point<Pixels>,
        font_size: f32,
        line_height: f32,
        margin_scale: f32,
    ) -> Option<(VCellBase, Bounds<Pixels>)> {
        if col_range.start >= all_columns.len() {
            return None;
        }
        let cols = &all_columns[col_range.start..col_range.end.min(all_columns.len())];
        let (cell_w, cell_h, row_step, col_gap) = Self::cell_metrics(font_size, line_height);
        let (pad_x, pad_y) = Self::pads(margin_scale);
        let col_step = cell_w + col_gap;
        let right_edge = f32::from(bounds.right()) - pad_x;
        let top_edge = f32::from(bounds.origin.y) + pad_y;
        let dx = right_edge - f32::from(pos.x);
        let dy = f32::from(pos.y) - top_edge;
        if dx < 0.0 || dy < 0.0 {
            return None;
        }
        let ci = (dx / col_step).floor() as usize;
        let in_col_x = dx - (ci as f32) * col_step;
        if in_col_x > cell_w {
            return None;
        }
        let at = dy / row_step;
        let col = cols.get(ci)?;
        let cell = col
            .iter()
            .find(|c| at >= c.pos && at < c.pos + c.adv.max(0.5))?
            .clone();
        let x = right_edge - (ci as f32 + 1.0) * cell_w - (ci as f32) * col_gap;
        let y = top_edge + cell.pos * row_step;
        let h = cell.box_h(row_step, cell_h);
        let rect = Bounds::new(point(px(x), px(y)), size(px(cell_w), px(h)));
        Some((cell, rect))
    }

    /// Hit-test a spoiler paragraph in vertical mode, with slight padding around spaces and
    /// blurred cloud edges so clicking anywhere along a spoiler column toggles it cleanly.
    pub(super) fn hit_test_spoiler_para(
        all_columns: &[Vec<VCellBase>],
        col_range: &Range<usize>,
        bounds: Bounds<Pixels>,
        pos: gpui::Point<Pixels>,
        font_size: f32,
        line_height: f32,
        margin_scale: f32,
    ) -> Option<usize> {
        if let Some((cell, _)) = Self::hit_test(
            all_columns,
            col_range,
            bounds,
            pos,
            font_size,
            line_height,
            margin_scale,
        ) {
            return cell.spoiler.then_some(cell.para_idx);
        }
        if col_range.start >= all_columns.len() {
            return None;
        }
        let cols = &all_columns[col_range.start..col_range.end.min(all_columns.len())];
        let (cell_w, _, row_step, col_gap) = Self::cell_metrics(font_size, line_height);
        let (pad_x, pad_y) = Self::pads(margin_scale);
        let col_step = cell_w + col_gap;
        let right_edge = f32::from(bounds.right()) - pad_x;
        let top_edge = f32::from(bounds.origin.y) + pad_y;
        let dx = right_edge - f32::from(pos.x);
        let dy = f32::from(pos.y) - top_edge;
        if dx < -font_size * 0.45 || dy < -font_size * 0.45 {
            return None;
        }
        let ci = ((dx + col_gap * 0.25).max(0.0) / col_step).floor() as usize;
        let col = cols.get(ci)?;
        let col_center_dx = (ci as f32) * col_step + cell_w * 0.5;
        if (dx - col_center_dx).abs() > cell_w * 0.5 + font_size * 0.45 {
            return None;
        }
        let at = dy / row_step;
        col.iter()
            .find(|c| c.spoiler && at >= c.pos - 0.45 && at <= c.pos + c.adv.max(0.5) + 0.45)
            .map(|c| c.para_idx)
    }

    pub(super) fn cell_byte_range(cell: &VCellBase) -> Option<Range<usize>> {
        let b = cell.byte_off?;
        let len = cell
            .tcy
            .as_deref()
            .map_or_else(|| cell.ch.len_utf8(), str::len);
        Some(b..b + len)
    }

    /// Append merged highlight rectangles for one `(para_idx, range)` inside a single column.
    /// Contiguous cells belonging to `range` merge into a single rect bridging the row gap.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn column_range_rects(
        col: &[VCellBase],
        col_x: f32,
        top_edge: f32,
        cell_w: f32,
        cell_h: f32,
        row_step: f32,
        para_idx: usize,
        range: &Range<usize>,
        out: &mut Vec<Bounds<Pixels>>,
    ) {
        if range.start >= range.end {
            return;
        }
        let mut run: Option<(f32, f32)> = None;
        for cell in col {
            let matches = cell.para_idx == para_idx
                && Self::cell_byte_range(cell)
                    .is_some_and(|cb| cb.start < range.end && cb.end > range.start);
            if matches {
                let y0 = top_edge + cell.pos * row_step;
                let y1 = y0 + cell.box_h(row_step, cell_h);
                run = Some(match run {
                    Some((a, b)) => (a.min(y0), b.max(y1)),
                    None => (y0, y1),
                });
            } else if let Some((y0, y1)) = run.take() {
                out.push(Bounds::new(
                    point(px(col_x), px(y0)),
                    size(px(cell_w), px((y1 - y0).max(2.0))),
                ));
            }
        }
        if let Some((y0, y1)) = run {
            out.push(Bounds::new(
                point(px(col_x), px(y0)),
                size(px(cell_w), px((y1 - y0).max(2.0))),
            ));
        }
    }

    /// Append merged highlight rectangles for all non-indent cells of `para_idx` inside a column.
    /// Used as the fallback Read Aloud paragraph highlight when no narrower sentence range is active.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn column_para_rects(
        col: &[VCellBase],
        col_x: f32,
        top_edge: f32,
        cell_w: f32,
        cell_h: f32,
        row_step: f32,
        para_idx: usize,
        out: &mut Vec<Bounds<Pixels>>,
    ) {
        let mut run: Option<(f32, f32)> = None;
        for cell in col {
            let matches = cell.para_idx == para_idx && cell.byte_off.is_some();
            if matches {
                let y0 = top_edge + cell.pos * row_step;
                let y1 = y0 + cell.box_h(row_step, cell_h);
                run = Some(match run {
                    Some((a, b)) => (a.min(y0), b.max(y1)),
                    None => (y0, y1),
                });
            } else if let Some((y0, y1)) = run.take() {
                out.push(Bounds::new(
                    point(px(col_x), px(y0)),
                    size(px(cell_w), px((y1 - y0).max(2.0))),
                ));
            }
        }
        if let Some((y0, y1)) = run {
            out.push(Bounds::new(
                point(px(col_x), px(y0)),
                size(px(cell_w), px((y1 - y0).max(2.0))),
            ));
        }
    }

    /// Return merged per-column window-space highlight rectangles for `(para_idx, ranges)`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn highlight_rects(
        all_columns: &[Vec<VCellBase>],
        col_range: &Range<usize>,
        bounds: Bounds<Pixels>,
        font_size: f32,
        line_height: f32,
        margin_scale: f32,
        para_idx: usize,
        ranges: &[Range<usize>],
    ) -> Vec<Bounds<Pixels>> {
        if col_range.start >= all_columns.len() || ranges.is_empty() {
            return Vec::new();
        }
        let cols = &all_columns[col_range.start..col_range.end.min(all_columns.len())];
        let (cell_w, cell_h, row_step, col_gap) = Self::cell_metrics(font_size, line_height);
        let (pad_x, pad_y) = Self::pads(margin_scale);
        let right_edge = f32::from(bounds.right()) - pad_x;
        let top_edge = f32::from(bounds.origin.y) + pad_y;
        let mut out = Vec::new();
        for (ci, col) in cols.iter().enumerate() {
            let col_x = right_edge - (ci as f32 + 1.0) * cell_w - (ci as f32) * col_gap;
            for range in ranges {
                Self::column_range_rects(
                    col, col_x, top_edge, cell_w, cell_h, row_step, para_idx, range, &mut out,
                );
            }
        }
        out
    }
}

impl IntoElement for VerticalPageElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for VerticalPageElement {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name(SharedString::from("reader-vertical-page")))
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();
        style.size.height = gpui::relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let cols = if self.col_range.start < self.all_columns.len() {
            &self.all_columns[self.col_range.start..self.col_range.end.min(self.all_columns.len())]
        } else {
            &[]
        };
        ensure_vertical_glyphs_cached(
            cols,
            &self.font_family,
            self.font_weight,
            self.font_size,
            self.script_lang,
            window,
        );
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Where the images are that lead somewhere.
        let mut linked_images: Vec<(Bounds<Pixels>, hanstat_reading_core::chapter::ChapterLink)> =
            Vec::new();
        let cols = if self.col_range.start < self.all_columns.len() {
            &self.all_columns[self.col_range.start..self.col_range.end.min(self.all_columns.len())]
        } else {
            &[]
        };
        let fs = f32::from(self.font_size);
        let fs_key = (fs * 10.0).round() as u32;
        let fw_key = self.font_weight.0.round() as u16;
        let (cell_w, cell_h, row_step, col_gap) = Self::cell_metrics(fs, self.line_height);
        let (pad_x, pad_y) = Self::pads(self.margin_scale);
        let right_edge = f32::from(bounds.right()) - pad_x;
        let top_edge = f32::from(bounds.origin.y) + pad_y;

        // Tate-chu-yoko cells, drawn after the glyph pass: (x, y, text).
        let mut tcy_cells: Vec<(f32, f32, Arc<str>)> = Vec::new();
        let mut hl_rects_buf: Vec<Bounds<Pixels>> = Vec::new();
        let mut col_paras: Vec<usize> = Vec::new();
        VERTICAL_GLYPH_CACHE.with(|c| {
            let map = c.borrow();
            for (ci, col) in cols.iter().enumerate() {
                let col_x = right_edge - (ci as f32 + 1.0) * cell_w - (ci as f32) * col_gap;
                if col_x + cell_w < f32::from(bounds.origin.x) {
                    break;
                }
                // Paint merged per-column highlights (Read Aloud + search + looked-up word)
                // before glyphs so multi-character runs form continuous rounded pills without cell gaps.
                let is_hidden_para = |p: usize| -> bool {
                    !self.revealed_spoilers.contains(&p)
                        && col.iter().any(|c| c.para_idx == p && c.spoiler)
                };
                if let Some((tp, tr)) = &self.tts_sent_hl
                    && !is_hidden_para(*tp)
                {
                    hl_rects_buf.clear();
                    Self::column_range_rects(
                        col,
                        col_x,
                        top_edge,
                        cell_w,
                        cell_h,
                        row_step,
                        *tp,
                        tr,
                        &mut hl_rects_buf,
                    );
                    for rect in &hl_rects_buf {
                        if rect.origin.y <= bounds.bottom() && rect.bottom() >= bounds.origin.y {
                            window.paint_quad(fill(*rect, self.tts_sent_bg).corner_radii(px(4.0)));
                        }
                    }
                } else if let Some(tp) = self.tts_para_hl
                    && !is_hidden_para(tp)
                {
                    hl_rects_buf.clear();
                    Self::column_para_rects(
                        col,
                        col_x,
                        top_edge,
                        cell_w,
                        cell_h,
                        row_step,
                        tp,
                        &mut hl_rects_buf,
                    );
                    for rect in &hl_rects_buf {
                        if rect.origin.y <= bounds.bottom() && rect.bottom() >= bounds.origin.y {
                            window.paint_quad(fill(*rect, self.tts_para_bg).corner_radii(px(4.0)));
                        }
                    }
                }
                if !self.saved_hl.is_empty() {
                    col_paras.clear();
                    for cell in col.iter() {
                        if cell.para_idx >= VERT_IMAGE {
                            continue;
                        }
                        if !col_paras.contains(&cell.para_idx) {
                            col_paras.push(cell.para_idx);
                        }
                    }
                    for &p_idx in &col_paras {
                        if let Some(entries) = self.saved_hl.get(&p_idx) {
                            for (_, range) in entries {
                                hl_rects_buf.clear();
                                Self::column_range_rects(
                                    col,
                                    col_x,
                                    top_edge,
                                    cell_w,
                                    cell_h,
                                    row_step,
                                    p_idx,
                                    range,
                                    &mut hl_rects_buf,
                                );
                                for rect in &hl_rects_buf {
                                    if rect.origin.y <= bounds.bottom()
                                        && rect.bottom() >= bounds.origin.y
                                    {
                                        window.paint_quad(
                                            fill(*rect, self.saved_bg).corner_radii(px(3.0)),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                if !self.search_hl.is_empty() {
                    col_paras.clear();
                    for cell in col.iter() {
                        if cell.spoiler && !self.revealed_spoilers.contains(&cell.para_idx) {
                            continue;
                        }
                        if !col_paras.contains(&cell.para_idx) {
                            col_paras.push(cell.para_idx);
                        }
                    }
                    for &p_idx in &col_paras {
                        if let Some(ranges) = self.search_hl.get(&p_idx) {
                            for range in ranges {
                                if self
                                    .search_active_hl
                                    .as_ref()
                                    .is_some_and(|(ap, ar)| *ap == p_idx && ar == range)
                                {
                                    continue;
                                }
                                hl_rects_buf.clear();
                                Self::column_range_rects(
                                    col,
                                    col_x,
                                    top_edge,
                                    cell_w,
                                    cell_h,
                                    row_step,
                                    p_idx,
                                    range,
                                    &mut hl_rects_buf,
                                );
                                for rect in &hl_rects_buf {
                                    if rect.origin.y <= bounds.bottom()
                                        && rect.bottom() >= bounds.origin.y
                                    {
                                        window.paint_quad(
                                            fill(*rect, self.search_bg).corner_radii(px(3.0)),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some((ap, ar)) = &self.search_active_hl
                    && !is_hidden_para(*ap)
                {
                    hl_rects_buf.clear();
                    Self::column_range_rects(
                        col,
                        col_x,
                        top_edge,
                        cell_w,
                        cell_h,
                        row_step,
                        *ap,
                        ar,
                        &mut hl_rects_buf,
                    );
                    for rect in &hl_rects_buf {
                        if rect.origin.y <= bounds.bottom() && rect.bottom() >= bounds.origin.y {
                            let clip = window.content_mask().bounds;
                            self.search_rects.borrow_mut().push((*rect, clip));
                            window.paint_quad(
                                fill(*rect, self.search_active_bg).corner_radii(px(4.0)),
                            );
                        }
                    }
                }
                if let Some((hl_p, ranges)) = &self.active_hl
                    && !is_hidden_para(*hl_p)
                {
                    for range in ranges {
                        hl_rects_buf.clear();
                        Self::column_range_rects(
                            col,
                            col_x,
                            top_edge,
                            cell_w,
                            cell_h,
                            row_step,
                            *hl_p,
                            range,
                            &mut hl_rects_buf,
                        );
                        for rect in &hl_rects_buf {
                            if rect.origin.y <= bounds.bottom() && rect.bottom() >= bounds.origin.y
                            {
                                window.paint_quad(fill(*rect, self.hl_bg).corner_radii(px(4.0)));
                            }
                        }
                    }
                }
                // Paint Gaussian cloud blur over any unrevealed spoiler words in this column.
                for blob in spoiler_vertical_blobs(
                    col,
                    col_x,
                    top_edge,
                    cell_w,
                    cell_h,
                    row_step,
                    fs,
                    &self.revealed_spoilers,
                ) {
                    if blob.rect.origin.y <= bounds.bottom()
                        && blob.rect.bottom() >= bounds.origin.y
                    {
                        let tex =
                            spoiler_blur_image(self.blur_rgb, self.dark_theme, true, blob.bucket);
                        let _ =
                            window.paint_image(blob.rect, gpui::Corners::default(), tex, 0, false);
                    }
                }
                for cell in col.iter() {
                    if cell.para_idx == VERT_RULE {
                        let col_h = (self.col_chars as f32 * row_step)
                            .min(f32::from(bounds.size.height) - pad_y * 2.0)
                            .max(40.0);
                        let line_h = col_h * 0.6;
                        let ly = top_edge + (col_h - line_h) * 0.5;
                        let lx = col_x + cell_w * 0.5;
                        window.paint_quad(fill(
                            Bounds::new(point(px(lx), px(ly)), size(px(1.5), px(line_h))),
                            self.border_color,
                        ));
                        continue;
                    }
                    if cell.para_idx == VERT_IMAGE {
                        if let Some(bi) = cell.byte_off
                            && let Some(block) = self.blocks.get(bi)
                            && let ChapterBlock::Image {
                                path,
                                meta,
                                size: own,
                                ..
                            } = block
                            && let Some((render_img, iw, ih)) = self.images.get(path)
                        {
                            let span_cols = (cell.pos.round() as usize).max(1);
                            let avail_w = (span_cols as f32 * (cell_w + col_gap) - col_gap)
                                .min(f32::from(bounds.size.width) - pad_x * 2.0)
                                .max(1.0);
                            let avail_h = (f32::from(bounds.size.height) - pad_y * 2.0).max(80.0);
                            let page_w = f32::from(bounds.size.width) - pad_x * 2.0;
                            let natural = own.unwrap_or((*iw, *ih));
                            let (w, h) = vertical_image_size(block, natural, fs, page_w, avail_h);
                            let scale = (avail_w / w.max(1.0)).min(1.0);
                            let (dw, dh) = (w * scale, h * scale);
                            let span_left =
                                (col_x + cell_w - avail_w).max(f32::from(bounds.origin.x) + pad_x);
                            let ix = span_left + (avail_w - dw) * 0.5;
                            let (above, below) =
                                crate::reader_state::image_insets(meta.as_deref(), avail_h, fs);
                            let iy = top_edge + above + (avail_h - above - below - dh) * 0.5;
                            let rect = Bounds::new(point(px(ix), px(iy)), size(px(dw), px(dh)));
                            if let Some(link) = meta.as_ref().and_then(|m| m.link.clone()) {
                                linked_images.push((rect, link));
                            }
                            let shown = match meta {
                                Some(m) if m.filter_invert && self.dark_theme => {
                                    super::items::inverted(render_img)
                                }
                                _ => render_img.clone(),
                            };
                            let _ = window.paint_image(
                                rect,
                                gpui::Corners::all(px(6.0)),
                                shown,
                                0,
                                false,
                            );
                        }
                        continue;
                    }
                    if cell.spoiler && !self.revealed_spoilers.contains(&cell.para_idx) {
                        continue;
                    }
                    let y = top_edge + cell.pos * row_step;
                    if y > f32::from(bounds.bottom()) {
                        break;
                    }
                    if let Some(p) = &cell.picture {
                        let (w, h) = p.size;
                        let at = point(
                            px(col_x + (cell_w - w) * 0.5),
                            px(y + (cell.adv * row_step - h) * 0.5),
                        );
                        let rect = Bounds::new(at, size(px(w), px(h)));
                        if let Some(link) = p.image.link.clone() {
                            linked_images.push((rect, link));
                        }
                        if let Some((image, ..)) = self.images.get(&p.image.path) {
                            let shown = if p.image.filter_invert && self.dark_theme {
                                super::items::inverted(image)
                            } else {
                                Arc::clone(image)
                            };
                            let _ =
                                window.paint_image(rect, gpui::Corners::default(), shown, 0, false);
                        }
                        continue;
                    }
                    // This cell's box: a full cell, or half of one.
                    let cell_h = cell.box_h(row_step, cell_h);
                    if let Some(st) = cell.mark
                        && (!self.highlight_by_anki
                            || crate::reader_state::highlight_status_visible(
                                st,
                                self.highlight_statuses,
                            ))
                    {
                        let base_col = match st {
                            Status::NotInAnki => self.word_colors[0],
                            Status::New => self.word_colors[1],
                            Status::Learning => self.word_colors[2],
                            Status::Young => self.word_colors[3],
                            Status::Mature | Status::Listed => self.word_colors[4],
                        };
                        if self.highlight_underline {
                            let mc = with_alpha(base_col, 0.78);
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(px(col_x + cell_w - 2.0), px(y)),
                                    size(px(2.0), px(cell_h)),
                                ),
                                mc,
                            ));
                        } else {
                            let mc = with_alpha(base_col, 0.22);
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(px(col_x), px(y)),
                                        size(px(cell_w), px(cell_h)),
                                    ),
                                    mc,
                                )
                                .corner_radii(px(3.0)),
                            );
                        }
                    }
                    if let Some(t) = &cell.tcy {
                        tcy_cells.push((col_x, y, t.clone()));
                        continue;
                    }
                    // Inline CSS overrides (color, opacity, background, left-side underline, strike).
                    let mut cell_ink = if cell.spoiler {
                        self.secondary_ink
                    } else {
                        self.ink
                    };
                    let mut cell_ul: Option<(Hsla, bool, bool, bool)> = None;
                    let mut cell_strike: Option<Hsla> = None;
                    if let Some(b) = cell.byte_off
                        && let Some(spans) = self.css_spans.get(cell.para_idx)
                    {
                        let mut opacity = 1.0_f32;
                        for (si, sp) in spans.iter().enumerate() {
                            if b >= sp.bytes.start && b < sp.bytes.end {
                                if let Some(bg) = sp.background {
                                    let mut bg = bg;
                                    bg.a *= sp.opacity.clamp(0.0, 1.0);
                                    window.paint_quad(
                                        fill(
                                            Bounds::new(
                                                point(px(col_x), px(y)),
                                                size(px(cell_w), px(cell_h)),
                                            ),
                                            bg,
                                        )
                                        .corner_radii(px(2.0)),
                                    );
                                }
                                if let Some(c) = sp.color {
                                    cell_ink = c;
                                }
                                opacity *= sp.opacity.clamp(0.0, 1.0);
                                let mut stroke = sp.color.unwrap_or(self.ink);
                                stroke.a *= sp.opacity.clamp(0.0, 1.0);
                                if sp.underline {
                                    let adj_top = b == sp.bytes.start
                                        && spans.iter().enumerate().any(|(j, o)| {
                                            j != si && o.underline && o.bytes.end == sp.bytes.start
                                        });
                                    let adj_bot = b + cell.ch.len_utf8() >= sp.bytes.end
                                        && spans.iter().enumerate().any(|(j, o)| {
                                            j != si && o.underline && o.bytes.start == sp.bytes.end
                                        });
                                    cell_ul = Some((stroke, sp.underline_wavy, adj_top, adj_bot));
                                }
                                if sp.strike {
                                    cell_strike = Some(stroke);
                                }
                            }
                        }
                        cell_ink.a *= opacity;
                    }
                    if cell.sideways {
                        // Turned a quarter clockwise about the cell's top: the
                        // baseline runs down the column, letter tops face
                        // right, the em box centred across the column.
                        let key = (
                            cell.ch,
                            true,
                            self.font_family.clone(),
                            fs_key,
                            fw_key,
                            self.script_lang,
                        );
                        if let Some(gd) = map.get(&key) {
                            let pivot = point(
                                px(col_x + cell_w * 0.5 - (gd.ascent - gd.descent) * 0.5),
                                px(y),
                            );
                            for &(font_id, glyph_id, rx, ry, _) in &gd.glyphs {
                                let _ = window.paint_glyph_quarter_turn(
                                    point(pivot.x + px(rx), pivot.y + px(ry)),
                                    pivot,
                                    font_id,
                                    glyph_id,
                                    self.font_size,
                                    cell_ink,
                                );
                            }
                        }
                    } else {
                        let key = (
                            cell.ch,
                            false,
                            self.font_family.clone(),
                            fs_key,
                            fw_key,
                            self.script_lang,
                        );
                        if let Some(gd) = map.get(&key) {
                            if gd.rotate_cw {
                                // UAX #50 `Tr`/`R` fallback rotation centred in the cell.
                                let pivot = point(
                                    px(col_x + cell_w * 0.5 - (gd.ascent - gd.descent) * 0.5),
                                    px(y + (cell_h - gd.width).max(0.0) * 0.5),
                                );
                                for &(font_id, glyph_id, rx, ry, _) in &gd.glyphs {
                                    let _ = window.paint_glyph_quarter_turn(
                                        point(pivot.x + px(rx), pivot.y + px(ry)),
                                        pivot,
                                        font_id,
                                        glyph_id,
                                        self.font_size,
                                        cell_ink,
                                    );
                                }
                            } else {
                                // Glyphs are placed in a full cell; a half cell keeps
                                // the inked half (`shift` moves it up).
                                let full_h = (row_step - 2.0).max(2.0);
                                let pad_top = (full_h - gd.ascent - gd.descent) * 0.5;
                                let baseline_y = y - cell.shift * row_step + pad_top + gd.ascent;
                                let gx_base = col_x + ((cell_w - gd.width) * 0.5).max(0.0);
                                for &(font_id, glyph_id, rx, ry, is_emoji) in &gd.glyphs {
                                    let pt = point(px(gx_base + rx), px(baseline_y + ry));
                                    if is_emoji {
                                        let _ = window.paint_emoji(
                                            pt,
                                            font_id,
                                            glyph_id,
                                            self.font_size,
                                        );
                                    } else {
                                        let _ = window.paint_glyph(
                                            pt,
                                            font_id,
                                            glyph_id,
                                            self.font_size,
                                            cell_ink,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    // Left-side vertical underline (CLREQ §5.6.1 专名号 / wavy 书名号甲式) & strike.
                    let rule_w = (fs * 0.065).clamp(1.0, 2.0);
                    if let Some((stroke, wavy, adj_top, adj_bot)) = cell_ul {
                        let trim_t = if adj_top { (fs * 0.0625).max(1.0) } else { 0.0 };
                        let trim_b = if adj_bot { (fs * 0.0625).max(1.0) } else { 0.0 };
                        let ux = col_x + (cell_w - fs) * 0.5 - rule_w - 1.5;
                        let uy0 = y + trim_t;
                        let uh = (cell_h - trim_t - trim_b).max(2.0);
                        if wavy {
                            let step = (fs * 0.14).clamp(2.5, 4.5);
                            let amp = (rule_w * 0.85).clamp(0.8, 1.8);
                            let mut cy = uy0;
                            let mut left_s = false;
                            while cy < uy0 + uh {
                                let sh = step.min(uy0 + uh - cy);
                                let sx = if left_s { ux - amp } else { ux + amp * 0.4 };
                                window.paint_quad(fill(
                                    Bounds::new(point(px(sx), px(cy)), size(px(rule_w), px(sh))),
                                    stroke,
                                ));
                                cy += sh;
                                left_s = !left_s;
                            }
                        } else {
                            window.paint_quad(fill(
                                Bounds::new(point(px(ux), px(uy0)), size(px(rule_w), px(uh))),
                                stroke,
                            ));
                        }
                    }
                    if let Some(stroke) = cell_strike {
                        let sx = col_x + cell_w * 0.5 - rule_w * 0.5;
                        window.paint_quad(fill(
                            Bounds::new(point(px(sx), px(y)), size(px(rule_w), px(cell_h))),
                            stroke,
                        ));
                    }
                }
            }
        });

        // Tate-chu-yoko: the run set horizontally, centred in its cell, narrowed
        // to fit one em. For `！？`/`！！`/`？？`/`？！` pairs, prefer the native 1-em
        // Unicode ligature (`⁉`/`‼`/`⁇`/`⁈`) when the font has it, else halfwidth pair.
        for (x, y, t) in tcy_cells {
            let mut f = font(self.font_family.clone());
            f.weight = self.font_weight;
            f.fallbacks = Some(crate::icons::cjk_fallbacks_for(self.script_lang));
            let shape_text = |text: &str, size: f32, window: &mut Window| {
                let run = gpui::TextRun {
                    len: text.len(),
                    font: f.clone(),
                    color: self.ink,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                window.text_system().shape_line(
                    SharedString::from(text.to_owned()),
                    px(size),
                    &[run],
                    None,
                )
            };
            let display: String = if let Some((lig, hw)) =
                hanstat_reading_core::typeset::tcy_bang_question_forms(&t)
            {
                let lig_s = lig.to_string();
                let probe = shape_text(&lig_s, fs, window);
                let has_lig = probe.runs.first().is_some_and(|r| {
                    window
                        .text_system()
                        .typographic_bounds(r.font_id, px(fs), lig)
                        .is_ok()
                });
                if has_lig { lig_s } else { hw.to_owned() }
            } else {
                t.to_string()
            };
            let mut size = fs;
            let mut shaped = shape_text(&display, size, window);
            let w = f32::from(shaped.width);
            if w > fs * 1.0 {
                size = (fs * fs / w).max(fs * 0.5);
                shaped = shape_text(&display, size, window);
            }
            let w = f32::from(shaped.width);
            let line_h = cell_h;
            let _ = shaped.paint(
                point(px(x + (cell_w - w) * 0.5), px(y + (cell_h - line_h) * 0.5)),
                px(line_h),
                window,
                cx,
            );
        }

        // Ruby in the gap to the right of each column; the columns themselves
        // are laid out as without it.
        if self.ruby.iter().any(|r| !r.is_empty())
            && let Some(rs) = ruby_size(fs, col_gap + 2.0)
        {
            let mut f = font(self.font_family.clone());
            f.fallbacks = Some(crate::icons::cjk_fallbacks_for(self.script_lang));
            f.features = gpui::FontFeatures(Arc::new(vec![("vert".into(), 1)]));
            let is_sans = {
                let lower = self.font_family.to_ascii_lowercase();
                lower.contains("sans")
                    || lower.contains("gothic")
                    || lower.contains("pingfang")
                    || self.font_family.contains('黑')
                    || self.font_family.contains('ゴ')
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
            let ink = with_alpha(self.ink, 0.9);
            let gen_ink = with_alpha(self.secondary_ink, 0.9);
            let hanmen_top = top_edge;
            let hanmen_bot = (top_edge + self.col_chars as f32 * row_step)
                .min(f32::from(bounds.bottom()) - pad_y);
            for (ci, col) in cols.iter().enumerate() {
                let col_x = right_edge - (ci as f32 + 1.0) * cell_w - (ci as f32) * col_gap;
                // Runs of cells under one ruby span: (span, first row, last row).
                let mut runs: Vec<(&RubySpan, usize, usize)> = Vec::new();
                for (ri, cell) in col.iter().enumerate() {
                    if cell.spoiler && !self.revealed_spoilers.contains(&cell.para_idx) {
                        continue;
                    }
                    let Some(b) = cell.byte_off else { continue };
                    let Some(span) = self.ruby.get(cell.para_idx).and_then(|spans| {
                        spans.iter().find(|r| b >= r.bytes.start && b < r.bytes.end)
                    }) else {
                        continue;
                    };
                    match runs.last_mut() {
                        Some((s, _, last)) if std::ptr::eq(*s, span) && *last + 1 == ri => {
                            *last = ri;
                        }
                        _ => runs.push((span, ri, ri)),
                    }
                }
                if runs.is_empty() {
                    continue;
                }
                // Each run's part of its reading: all of it, or in proportion to
                // the base bytes in this column when the base breaks across columns.
                let mut parts: Vec<(Vec<char>, bool, bool)> = Vec::with_capacity(runs.len());
                let mut placed_runs: Vec<RubyRun> = Vec::with_capacity(runs.len());
                for &(span, first, last) in &runs {
                    let text: Vec<char> = span.text.chars().collect();
                    let span_len = span.bytes.len().max(1) as f32;
                    let at = |cell: &VCellBase, end: bool| {
                        let cb = Self::cell_byte_range(cell);
                        let b = if end {
                            cb.map_or(span.bytes.end, |r| r.end)
                        } else {
                            cb.map_or(span.bytes.start, |r| r.start)
                        };
                        (((b.saturating_sub(span.bytes.start)) as f32 / span_len)
                            * text.len() as f32)
                            .round() as usize
                    };
                    let from = at(&col[first], false).min(text.len());
                    let to = at(&col[last], true).clamp(from, text.len());
                    let part = text[from..to].to_vec();
                    let part_str: String = part.iter().collect();
                    let is_pinyin = hanstat_reading_core::typeset::is_pinyin_reading(&part_str);
                    // The base's em box: the glyph is centred in its cell.
                    let b0 = top_edge + col[first].pos * row_step + (cell_h - fs) * 0.5;
                    let b1 = top_edge + (col[last].pos + col[last].adv) * row_step
                        - (row_step - cell_h)
                        - (cell_h - fs) * 0.5;
                    let mut rr = if is_pinyin {
                        RubyRun::pinyin(b0, b1, vec![rs; part.len()])
                    } else {
                        RubyRun::kana(b0, b1, vec![rs; part.len()])
                    };
                    // JLREQ §3.3.8: disallow ruby overhang onto adjacent kanji (cl-19) or
                    // top-right vertical stops (`。`, `，`, `、`); cap other overhang to 0.5 em.
                    if first > 0 && hanstat_reading_core::chars::is_han(col[first - 1].ch) {
                        rr.max_overhang_l = 0.0;
                    } else if first > 0 {
                        rr.max_overhang_l = rs;
                    }
                    if last + 1 < col.len()
                        && (hanstat_reading_core::chars::is_han(col[last + 1].ch)
                            || hanstat_reading_core::typeset::is_corner_vertical_punct(
                                col[last + 1].ch,
                            ))
                    {
                        rr.max_overhang_r = 0.0;
                    } else if last + 1 < col.len() {
                        rr.max_overhang_r = rs;
                    }
                    placed_runs.push(rr);
                    parts.push((part, span.generated, is_pinyin));
                }
                let placed = place_ruby(&placed_runs, hanmen_top, hanmen_bot);
                // Right of the base's em box, 2 px off it.
                let x = col_x + (cell_w + fs) * 0.5 + 2.0;
                for (pos, (part, generated, is_pinyin)) in placed.iter().zip(&parts) {
                    let color = if *generated { gen_ink } else { ink };
                    let rf = if *is_pinyin { &pinyin_f } else { &f };
                    for (y, ch) in pos.iter().zip(part) {
                        let t = ch.to_string();
                        let run = gpui::TextRun {
                            len: t.len(),
                            font: rf.clone(),
                            color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let shaped = window.text_system().shape_line(
                            SharedString::from(t),
                            px(rs),
                            &[run],
                            None,
                        );
                        let w = f32::from(shaped.width);
                        let _ = shaped.paint(
                            point(px(x + (rs - w).max(0.0) * 0.5), px(*y)),
                            px(rs),
                            window,
                            cx,
                        );
                    }
                }
            }
        }

        // Emphasis marks (傍点) beside each character, right unless the book
        // says left (or ruby already occupies the right side, JLREQ §3.3.9);
        // in the column gap, so the columns do not move.
        if self.emphasis.iter().any(|e| !e.is_empty())
            && let Some(ms) = ruby_size(fs, col_gap + 2.0)
        {
            let mut f = font(self.font_family.clone());
            f.fallbacks = Some(crate::icons::cjk_fallbacks_for(self.script_lang));
            let default_ink = with_alpha(self.ink, 0.9);
            let chinese = self.lang.is_zh();
            for (ci, col) in cols.iter().enumerate() {
                let col_x = right_edge - (ci as f32 + 1.0) * cell_w - (ci as f32) * col_gap;
                for cell in col.iter() {
                    if cell.para_idx == VERT_RULE {
                        let col_h = (self.col_chars as f32 * row_step)
                            .min(f32::from(bounds.size.height) - pad_y * 2.0)
                            .max(40.0);
                        let line_h = col_h * 0.6;
                        let ly = top_edge + (col_h - line_h) * 0.5;
                        let lx = col_x + cell_w * 0.5;
                        window.paint_quad(fill(
                            Bounds::new(point(px(lx), px(ly)), size(px(1.5), px(line_h))),
                            self.border_color,
                        ));
                        continue;
                    }
                    if cell.para_idx == VERT_IMAGE {
                        continue;
                    }
                    if cell.spoiler && !self.revealed_spoilers.contains(&cell.para_idx) {
                        continue;
                    }
                    let Some(b) = cell.byte_off else { continue };
                    if !takes_emphasis(cell.ch) {
                        continue;
                    }
                    let Some(span) = self.emphasis.get(cell.para_idx).and_then(|spans| {
                        spans.iter().find(|e| b >= e.bytes.start && b < e.bytes.end)
                    }) else {
                        continue;
                    };
                    let mark = span.mark.mark_for(true, chinese).to_owned();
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
                    let has_ruby = self.ruby.get(cell.para_idx).is_some_and(|spans| {
                        spans.iter().any(|r| b >= r.bytes.start && b < r.bytes.end)
                    });
                    // Avoid ruby+emphasis collision (JLREQ §3.3.9): move emphasis to the left side
                    // if ruby already sits on the right side of this character.
                    let on_left = span.left || has_ruby;
                    let x = if on_left {
                        col_x + (cell_w - fs) * 0.5 - 1.0 - ms * 0.5
                    } else {
                        col_x + (cell_w + fs) * 0.5 + 1.0 + ms * 0.5
                    };
                    let y = top_edge + (cell.pos + cell.adv * 0.5) * row_step
                        - (row_step - cell_h) * 0.5;
                    paint_mark_centred(&shaped, &mark, ms, x, y, window, cx);
                }
            }
        }

        // Two O(1) window mouse listeners total instead of ~1,800 per-cell listeners.
        let lh = self.line_height;
        let ms = self.margin_scale;
        let ruby_right = if (self.ruby.iter().any(|r| !r.is_empty())
            || self.emphasis.iter().any(|e| e.iter().any(|s| !s.left)))
            && let Some(rs) = ruby_size(fs, col_gap + 2.0)
        {
            ((cell_w + fs) * 0.5 + 1.0 + rs - cell_w).max(0.0)
        } else {
            0.0
        };
        self.hover_targets.register_vertical(
            hitbox.clone(),
            bounds,
            self.chapter_idx,
            Arc::clone(&self.all_columns),
            self.col_range.clone(),
            fs,
            lh,
            ms,
            ruby_right,
        );
        let hb_hover = hitbox.clone();
        let ent_hover = self.entity.clone();
        let cols_hover = Arc::clone(&self.all_columns);
        let range_hover = self.col_range.clone();
        let revealed_hover = Arc::clone(&self.revealed_spoilers);
        let ch_idx = self.chapter_idx;
        let modifier = self.modifier;
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase != gpui::DispatchPhase::Bubble || !hb_hover.is_hovered(window) {
                return;
            }
            let watch_auto_hide = {
                let app_r = ent_hover.read(cx);
                app_r.dict_engine.config.auto_hide && app_r.active_lookup.is_some()
            };
            if !modifier.is_held(&ev.modifiers) && !watch_auto_hide {
                return;
            }
            let Some((cell, cell_rect)) =
                Self::hit_test(&cols_hover, &range_hover, bounds, ev.position, fs, lh, ms)
            else {
                return;
            };
            if cell.spoiler && !revealed_hover.contains(&cell.para_idx) {
                return;
            }
            let Some(byte_idx) = cell.byte_off else {
                return;
            };
            let p_idx = cell.para_idx;
            let mod_held = modifier.is_held(&ev.modifiers);
            let anchor = LookupAnchor::vertical(
                Arc::clone(&cols_hover),
                range_hover.clone(),
                bounds,
                fs,
                lh,
                ms,
                ruby_right,
            );
            ent_hover.update(cx, |this, cx| {
                this.note_pointer_on_text(ev.position);
                if !mod_held || this.popup_resize_drag.is_some() {
                    return;
                }
                if let Some(cur) = &this.active_lookup
                    && cur.chapter_idx == ch_idx
                    && cur.para_idx == p_idx
                    && cur.byte_start == byte_idx
                {
                    return;
                }
                let Some(text) = this
                    .store
                    .open_book
                    .as_ref()
                    .and_then(|b| b.chapters.get(ch_idx))
                    .and_then(|c| c.paragraphs.get(p_idx))
                    .cloned()
                else {
                    return;
                };
                this.schedule_or_trigger_reader_hover_lookup(
                    ch_idx,
                    p_idx,
                    0,
                    byte_idx,
                    &text,
                    cell_rect,
                    Some(anchor),
                    cx,
                );
            });
        });

        let hb_rc = hitbox.clone();
        let ent_rc = self.entity.clone();
        let cols_rc = Arc::clone(&self.all_columns);
        let range_rc = self.col_range.clone();
        let revealed_rc = Arc::clone(&self.revealed_spoilers);
        let links_rc = Arc::clone(&self.links);
        let saved_rc = Arc::clone(&self.saved_hl);
        let book_id_rc = self.book_id.clone();
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            if phase != gpui::DispatchPhase::Bubble || !hb_rc.is_hovered(window) {
                return;
            }
            if ev.button == MouseButton::Left {
                if let Some((_, link)) =
                    linked_images.iter().find(|(r, _)| r.contains(&ev.position))
                {
                    cx.stop_propagation();
                    let link = link.clone();
                    ent_rc.update(cx, |this, cx| {
                        this.follow_epub_link(
                            link.spine as usize,
                            link.fragment.as_deref(),
                            link.footnote,
                            cx,
                        );
                    });
                    return;
                }
                if let Some(p_idx) = Self::hit_test_spoiler_para(
                    &cols_rc,
                    &range_rc,
                    bounds,
                    ev.position,
                    fs,
                    lh,
                    ms,
                ) {
                    cx.stop_propagation();
                    ent_rc.update(cx, |this, cx| {
                        let key = (ch_idx, p_idx);
                        if !this.reader_revealed_spoilers.remove(&key) {
                            this.reader_revealed_spoilers.insert(key);
                        }
                        cx.notify();
                    });
                    return;
                }
                if let Some((cell, _)) =
                    Self::hit_test(&cols_rc, &range_rc, bounds, ev.position, fs, lh, ms)
                    && let Some(boff) = cell.byte_off
                    && cell.para_idx < VERT_IMAGE
                {
                    if let Some(lk) = links_rc
                        .get(cell.para_idx)
                        .and_then(|v| {
                            v.iter()
                                .find(|l| boff >= l.bytes.start && boff < l.bytes.end)
                        })
                        .cloned()
                    {
                        cx.stop_propagation();
                        ent_rc.update(cx, |this, cx| {
                            this.follow_epub_link(
                                lk.spine,
                                lk.fragment.as_deref(),
                                lk.footnote,
                                cx,
                            );
                        });
                        return;
                    }
                    if let Some((item_id, _)) = saved_rc
                        .get(&cell.para_idx)
                        .and_then(|v| v.iter().find(|(_, r)| boff >= r.start && boff < r.end))
                        .cloned()
                    {
                        let bid = book_id_rc.clone();
                        cx.stop_propagation();
                        ent_rc.update(cx, |this, cx| {
                            this.open_saved_item_note_editor(bid, item_id, false, cx);
                        });
                        return;
                    }
                }
                return;
            }
            if ev.button != MouseButton::Right {
                return;
            }
            let Some((cell, _)) =
                Self::hit_test(&cols_rc, &range_rc, bounds, ev.position, fs, lh, ms)
            else {
                return;
            };
            if cell.spoiler && !revealed_rc.contains(&cell.para_idx) {
                return;
            }
            let p_idx = cell.para_idx;
            let boff = cell.byte_off;
            let hit_saved_id = boff.and_then(|b| {
                saved_rc
                    .get(&p_idx)
                    .and_then(|v| v.iter().find(|(_, r)| b >= r.start && b < r.end))
                    .map(|(id, _)| id.clone())
            });
            let pos = ev.position;
            ent_rc.update(cx, |this, cx| {
                let para_text = this
                    .store
                    .open_book
                    .as_ref()
                    .and_then(|b| b.chapters.get(ch_idx))
                    .and_then(|c| c.paragraphs.get(p_idx))
                    .cloned()
                    .unwrap_or_default();
                let (sent, ctx_opt) = sentence_and_context_at(&para_text, boff);
                if !sent.is_empty() {
                    this.reader_context_menu = Some(ReaderContextMenu {
                        in_note: false,
                        position: pos,
                        para_idx: p_idx,
                        text: sent,
                        context: ctx_opt,
                        saved_item_id: hit_saved_id.clone(),
                    });
                    cx.notify();
                }
            });
        });
    }
}
