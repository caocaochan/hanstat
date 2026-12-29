//! One entry of the dictionary popup.

use super::*;

pub(crate) fn resolve_tone_color(
    tone: u8,
    cfg: &crate::dict_popup::PopupConfig,
    app_th: &YeduTheme,
) -> Hsla {
    if let Some(custom) = cfg.custom_tone_colors
        && (1..=4).contains(&tone)
    {
        let [r, g, b] = custom[(tone - 1) as usize];
        return hex(((r as u32) << 16) | ((g as u32) << 8) | (b as u32));
    }
    app_th.tone_color(tone)
}

pub(crate) fn resolve_pitch_color(
    accent: hanstat_reading_core::ja::Accent,
    cfg: &crate::dict_popup::PopupConfig,
    app_th: &YeduTheme,
) -> Hsla {
    use hanstat_reading_core::ja::Accent;
    if let Some(custom) = cfg.custom_pitch_colors {
        let i = match accent {
            Accent::Heiban => 0,
            Accent::Atamadaka => 1,
            Accent::Nakadaka => 2,
            Accent::Odaka => 3,
        };
        let [r, g, b] = custom[i];
        return hex(((r as u32) << 16) | ((g as u32) << 8) | (b as u32));
    }
    app_th.pitch_color(accent)
}

pub(super) fn resolve_gender_color(
    gender: hanstat::dict::lookup::GrammaticalGender,
    cfg: &crate::dict_popup::PopupConfig,
    app_th: &YeduTheme,
) -> Hsla {
    use hanstat::dict::lookup::GrammaticalGender;
    if let Some(custom) = cfg.custom_gender_colors {
        let i = match gender {
            GrammaticalGender::Masculine | GrammaticalGender::MasculineFeminine => 0,
            GrammaticalGender::Feminine => 1,
            GrammaticalGender::Neuter => 2,
        };
        let [r, g, b] = custom[i];
        return hex(((r as u32) << 16) | ((g as u32) << 8) | (b as u32));
    }
    match gender {
        GrammaticalGender::Masculine => app_th.blue,
        GrammaticalGender::Feminine => app_th.red,
        GrammaticalGender::Neuter => app_th.green,
        GrammaticalGender::MasculineFeminine => app_th.mauve,
    }
}

/// A glossary line as one text, for the popup and for cards.
pub(crate) struct GlossText {
    pub(crate) text: String,
    pub(crate) highlights: Vec<(Range<usize>, HighlightStyle)>,
    pub(crate) links: Vec<(Range<usize>, String)>,
    /// Bytes of the arrow of a line that folds.
    pub(crate) arrow: usize,
}

pub(crate) fn gloss_text(
    line: &hanstat_dict::gloss::GlossLine,
    is_summary: bool,
    _open: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> GlossText {
    let mut buf = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let arrow_len = 0;

    let mut spaced = true;
    let mut si = 0usize;
    let spans = &line.spans;
    let mut links: Vec<(Range<usize>, String)> = Vec::new();
    let mut link = |range: Range<usize>, sp: &GlossSpan| {
        if let Some(q) = sp.link.as_deref().map(str::trim).filter(|q| !q.is_empty())
            && !range.is_empty()
        {
            links.push((range, q.to_owned()));
        }
    };
    while si < spans.len() {
        let first = &spans[si];
        if first.pill == GlossPill::None {
            let start = buf.len();
            buf.push_str(&first.text);
            let end = buf.len();
            link(start..end, first);
            if end > start {
                let hl = gloss_span_highlight(first, is_summary, rth, app_th);
                if hl != HighlightStyle::default() {
                    highlights.push((start..end, hl));
                }
                if let Some(last_ch) = first.text.chars().last() {
                    spaced = last_ch.is_whitespace();
                }
            }
            si += 1;
            continue;
        }
        let mut sj = si;
        while sj < spans.len() && spans[sj].pill == first.pill && spans[sj].pill_id == first.pill_id
        {
            sj += 1;
        }
        if !spaced {
            buf.push(' ');
        }
        let pill_start = buf.len();
        buf.push('\u{2009}');
        for sp in &spans[si..sj] {
            let at = buf.len();
            buf.push_str(sp.text.trim());
            link(at..buf.len(), sp);
        }
        buf.push('\u{2009}');
        let pill_end = buf.len();
        highlights.push((
            pill_start..pill_end,
            gloss_span_highlight(first, false, rth, app_th),
        ));
        spaced = false;
        if sj < spans.len()
            && spans[sj].pill == GlossPill::None
            && spans[sj]
                .text
                .chars()
                .next()
                .is_some_and(|c| !c.is_whitespace())
        {
            buf.push(' ');
            spaced = true;
        }
        si = sj;
    }
    GlossText {
        text: buf,
        highlights,
        links,
        arrow: arrow_len,
    }
}

/// Font size and line height, where a plain line has `fs` and `lh`.
pub(crate) fn gloss_line_size(
    line: &hanstat_dict::gloss::GlossLine,
    fs: f32,
    lh: f32,
) -> (f32, f32) {
    let all_small = !line.spans.is_empty()
        && line
            .spans
            .iter()
            .filter(|s| !s.text.trim().is_empty())
            .all(|s| s.small);
    match line.kind {
        GlossLineKind::Footer => ((fs * 0.78).round().max(10.0), (fs * 1.15).round().max(13.0)),
        GlossLineKind::Note => ((fs * 0.88).round().max(10.5), (lh * 0.90).round().max(14.0)),
        GlossLineKind::Example if all_small => {
            ((fs * 0.85).round().max(10.5), (lh * 0.88).round().max(14.0))
        }
        GlossLineKind::Example => ((fs * 0.94).round().max(11.0), (lh * 0.94).round().max(15.0)),
        GlossLineKind::Plain if all_small => {
            ((fs * 0.86).round().max(10.5), (lh * 0.88).round().max(14.0))
        }
        GlossLineKind::Plain => (fs, lh),
    }
}

/// Space above and below a line.
pub(crate) fn gloss_line_gaps(
    line: &hanstat_dict::gloss::GlossLine,
    prev_kind: Option<GlossLineKind>,
) -> (f32, f32) {
    let top_pad = match line.kind {
        GlossLineKind::Footer => 3.0,
        GlossLineKind::Example if prev_kind != Some(GlossLineKind::Example) => 2.5,
        GlossLineKind::Note if prev_kind != Some(GlossLineKind::Note) => 2.5,
        GlossLineKind::Plain
            if !line.marker.is_empty()
                && line.marker != "•"
                && matches!(
                    prev_kind,
                    Some(GlossLineKind::Example | GlossLineKind::Note)
                ) =>
        {
            3.0
        }
        _ => 0.0,
    };
    let bot_pad = match line.kind {
        GlossLineKind::Footer => 1.0,
        GlossLineKind::Example => 1.5,
        GlossLineKind::Note => 2.0,
        GlossLineKind::Plain => 2.5,
    };
    (top_pad, bot_pad)
}

/// Whether the line is only tags.
pub(crate) fn gloss_pills_only(line: &hanstat_dict::gloss::GlossLine) -> bool {
    line.kind == GlossLineKind::Plain
        && line.marker.is_empty()
        && !line.spans.is_empty()
        && line.spans.iter().any(|s| s.pill != GlossPill::None)
        && line
            .spans
            .iter()
            .all(|s| (s.pill != GlossPill::None && s.link.is_none()) || s.text.trim().is_empty())
}

/// The popup's borders, padding and scroll bar at the sides, px.
const POPUP_SIDES: f32 = 30.0;

/// About how wide the longest part of `word` is that has no place to break.
fn unbreakable_width(word: &str, font_size: f32) -> f32 {
    word.split_inclusive([' ', '-'])
        .map(|part| {
            part.trim_end()
                .chars()
                .map(crate::reader_state::char_width_em)
                .sum::<f32>()
        })
        .fold(0.0, f32::max)
        * font_size
        * 1.04
}

/// One icon beside the word, as on the phone: plain, and filled when it is on.
fn action(
    id: (&'static str, usize),
    which: Icon,
    on: bool,
    tint: Hsla,
    click: bool,
    rth: &ReaderTheme,
) -> gpui::Stateful<Div> {
    let hover = with_alpha(rth.muted(), 0.16);
    div()
        .id(id)
        .size(px(30.0))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .when(click, |d| {
            d.cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(hover))
        })
        .child(icon(which, 18.0, on, tint))
}

/// Text to pronounce for a popup entry: the kana reading for Japanese when
/// available, otherwise the headword.
pub(super) fn popup_spoken_text(g: &crate::dict_popup::PopupGroup, lang: Lang) -> String {
    if lang.is_ja() {
        let raw = g.raw_reading.trim();
        if !raw.is_empty() {
            return raw.to_owned();
        }
        let kana: String = g.reading_tones.iter().map(|(s, _)| s.as_str()).collect();
        let trimmed = kana.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    g.headword.trim().to_owned()
}

pub(super) fn render_popup_row(
    app: &YeduApp,
    lookup: &ActiveLookup,
    ix: usize,
    row: &PopupRow,
    pctx: &PopupRenderCtx,
) -> AnyElement {
    let rth = &pctx.rth;
    let app_th = &pctx.app_th;
    let level = pctx.level;
    let id_base = level * 100_000;

    match row {
        PopupRow::GroupHeader { gi } => {
            let Some(g) = lookup.groups.get(*gi) else {
                return div().into_any_element();
            };
            let gi = *gi;
            let level_lists = app.store.known.level_lists();
            let lang_for_word = pctx.lang;
            let lib_counts = app.lib_word_counts[lang_for_word].as_ref();
            let book_counts = app.book_word_counts.as_ref();

            let known_word = app.known_word_of(g).to_owned();
            let known_state = app.word_known_state(&known_word, lang_for_word);
            let anki_raw_status = app.word_anki_status(&g.book_word, lang_for_word);
            let word_for_known = known_word.clone();
            let word_for_unknown = known_word;
            // A name is forced as written (a Japanese key may be another word's).
            let word_for_name = g.written.clone();
            let is_name_active = app.is_word_name(&word_for_name, lang_for_word);
            let pop_cfg = &app.dict_engine.config;
            let configured = pop_cfg.anki.profile(lang_for_word).configured();

            let mut reading_row = div()
                .max_w_full()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap(px(4.0))
                .text_size(px(pctx.read_fs))
                .font_weight(FontWeight::SEMIBOLD);

            // Tone colours are for pinyin; a Japanese reading is plain kana,
            // with its pitch accent when a pitch dictionary has the word.
            let tones_apply = !lang_for_word.is_ja();
            let pitch_reading: String = if lang_for_word.is_ja() && !g.pitch.is_empty() {
                let r: String = g.reading_tones.iter().map(|(s, _)| s.as_str()).collect();
                if r.is_empty() { g.headword.clone() } else { r }
            } else {
                String::new()
            };
            let morae = hanstat_reading_core::ja::morae(&pitch_reading);
            let accent = g
                .pitch
                .first()
                .map(|&p| hanstat_reading_core::ja::Accent::of(p, morae.len()));
            let accent_color = accent.map(|a| resolve_pitch_color(a, pop_cfg, app_th));
            if pop_cfg.shows("reading")
                && let (Some(&downstep), false) = (g.pitch.first(), morae.is_empty())
            {
                let heights = hanstat_reading_core::ja::pitch_heights(downstep, morae.len());
                let col = match accent_color {
                    Some(c) if pop_cfg.pitch_colors => c,
                    _ => rth.subtle(),
                };
                let line = rth.subtle();
                let mut kana = div().flex().items_baseline();
                for (i, m) in morae.iter().enumerate() {
                    let mut el = div().text_color(col).child(
                        pctx.text(ix, 100 + i, if i == 0 { "\n" } else { "" }, m.to_string())
                            .joined(100, 100 + morae.len() - 1),
                    );
                    if pop_cfg.pitch_line {
                        el = el.border_color(line).pt(px(1.0));
                        if heights[i] {
                            el = el.border_t_1();
                        }
                        if downstep as usize == i + 1 {
                            el = el.border_r_1();
                        }
                    }
                    kana = kana.child(el);
                }
                reading_row = reading_row.child(kana).child(
                    div()
                        .text_color(rth.subtle())
                        .font_weight(FontWeight::NORMAL)
                        .text_size(px(pctx.read_fs * 0.85))
                        .child(pctx.text(
                            ix,
                            500,
                            " ",
                            format!(
                                "[{}]",
                                g.pitch
                                    .iter()
                                    .map(|p| p.to_string())
                                    .collect::<Vec<_>>()
                                    .join("·")
                            ),
                        )),
                );
            }
            if pop_cfg.shows("reading") && morae.is_empty() && !g.reading_tones.is_empty() {
                // One word and one text, so that it is selected and copied as one.
                let mut reading = String::new();
                let mut tones = Vec::new();
                for (syl, tone) in &g.reading_tones {
                    // As in xī'ān.
                    if tones_apply
                        && !reading.is_empty()
                        && syl.starts_with(|c| "aāáǎàeēéěèoōóǒò".contains(c))
                    {
                        reading.push('\'');
                    }
                    let col = if pop_cfg.tone_colors && tones_apply {
                        resolve_tone_color(*tone, pop_cfg, app_th)
                    } else {
                        rth.subtle()
                    };
                    let start = reading.len();
                    reading.push_str(syl);
                    tones.push((start..reading.len(), HighlightStyle::color(col)));
                }
                reading_row =
                    reading_row.child(pctx.text(ix, 100, "\n", reading).highlights(tones));
            }
            // The IPA stands over the word when nothing else does.
            let read =
                pop_cfg.shows("reading") && (!morae.is_empty() || !g.reading_tones.is_empty());
            let mut pron = (pop_cfg.shows("ipa") && !g.pron.is_empty()).then(|| {
                div()
                    .min_w_0()
                    .max_w_full()
                    .text_size(px(pctx.read_fs))
                    .text_color(rth.subtle())
                    // Each its own box: a line breaks between two of them.
                    .flex()
                    .flex_wrap()
                    .gap_x(px(4.0))
                    .children(g.pron.iter().enumerate().map(|(i, p)| {
                        let last = i + 1 == g.pron.len();
                        div().max_w_full().child(pctx.text(
                            ix,
                            (if read { 4000 } else { 600 }) + i,
                            if read || i > 0 { " " } else { "\n" },
                            if last { p.clone() } else { format!("{p} ·") },
                        ))
                    }))
            });
            if !read && let Some(pron) = pron.take() {
                reading_row = reading_row.child(pron);
            }

            let gender_article = g
                .gender
                .filter(|_| pop_cfg.shows("article"))
                .and_then(|gd| gd.article(lang_for_word));
            let gender_color = g.gender.map(|gd| resolve_gender_color(gd, pop_cfg, app_th));
            let word_before = if gender_article.is_some() { " " } else { "\n" };
            let word_color = match (accent_color, gender_color) {
                (Some(c), _) if pop_cfg.pitch_colors_word => c,
                (_, Some(c)) if pop_cfg.gender_colors_word => c,
                _ => rth.text(),
            };
            let word_tone = |i: usize| {
                let (_, tone) = g.reading_tones.get(i)?;
                (pop_cfg.tone_colors_word && tones_apply)
                    .then(|| resolve_tone_color(*tone, pop_cfg, app_th))
            };
            let mut tones = Vec::new();
            let han = g
                .headword
                .char_indices()
                .filter(|&(_, c)| hanstat::chars::is_han(c));
            for (i, (at, ch)) in han.enumerate() {
                if let Some(col) = word_tone(i) {
                    tones.push((at..at + ch.len_utf8(), HighlightStyle::color(col)));
                }
            }
            // Several pronunciations are a line of text, not a reading of the word below.
            let pron_line = !read && g.pron.len() > 1;
            let headword_el = div()
                .flex()
                .flex_col()
                .map(|d| {
                    if pron_line {
                        d.items_start()
                    } else {
                        d.items_center()
                    }
                })
                .min_w_0()
                .max_w_full()
                .when(read || (pop_cfg.shows("ipa") && !g.pron.is_empty()), |d| {
                    d.child(reading_row)
                })
                .child(
                    div()
                        .max_w_full()
                        .text_size(px(pctx.head_fs))
                        .line_height(px((pctx.head_fs * 1.3).round()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(word_color)
                        .child(
                            pctx.text(ix, 1000, word_before, g.headword.clone())
                                .highlights(tones),
                        ),
                );

            // A word too long to stand beside the icons whole gets a line of its own.
            let spoken_word = popup_spoken_text(g, lang_for_word);
            let show_speak = pop_cfg.shows("speak") && !spoken_word.is_empty();
            let speaking_this = app.popup_word_audio_active == Some((level, gi));
            let icons = ["known", "name", "save", "history", "card"]
                .iter()
                .filter(|k| pop_cfg.shows(k))
                .count();
            let speak_w = if show_speak { 38.0 } else { 0.0 };
            let own_line = pctx.width > 0.0
                && unbreakable_width(&g.headword, pctx.head_fs) + speak_w
                    > pctx.width - POPUP_SIDES - 8.0 - icons as f32 * 30.0;
            let mut header = div()
                .w_full()
                .flex()
                .map(|d| {
                    if own_line {
                        d.flex_col()
                    } else {
                        d.items_center().justify_between()
                    }
                })
                .gap(px(if own_line { 0.0 } else { 8.0 }))
                .child(
                    div()
                        .id(("pop-word", id_base + gi))
                        .cursor(CursorStyle::IBeam)
                        .flex()
                        .flex_wrap()
                        .items_end()
                        .gap_x(px(8.0))
                        .min_w_0()
                        .when_some(gender_article, |d, art| {
                            let pill_col = if pop_cfg.gender_colors {
                                gender_color.unwrap_or_else(|| rth.accent())
                            } else {
                                rth.subtle()
                            };
                            d.child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(5.0))
                                    .bg(with_alpha(pill_col, 0.14))
                                    .border_1()
                                    .border_color(with_alpha(pill_col, 0.35))
                                    .text_size(px((pctx.read_fs * 0.85).max(11.0)))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pill_col)
                                    .child(pctx.text(ix, 900, "\n", art)),
                            )
                        })
                        .child(headword_el)
                        .when(show_speak, |d| {
                            let word_to_speak = spoken_word.clone();
                            let app_c = pctx.app_ent.clone();
                            d.child(
                                action(
                                    ("pop-speak", id_base + gi),
                                    Icon::Sound,
                                    speaking_this,
                                    if speaking_this {
                                        rth.accent()
                                    } else {
                                        rth.text()
                                    },
                                    true,
                                    rth,
                                )
                                .tooltip(tip("Pronounce word", app_th.dark))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(move |_, _, cx| {
                                    let text = word_to_speak.clone();
                                    app_c.update(cx, |this, cx| {
                                        this.speak_popup_word(
                                            level,
                                            gi,
                                            text,
                                            lang_for_word,
                                            cx,
                                        );
                                    });
                                }),
                            )
                        })
                        .children(pron)
                        .when(
                            pop_cfg.shows("status") && matches!(
                                anki_raw_status,
                                Some(hanstat::anki::Status::New | hanstat::anki::Status::Learning)
                            ),
                            |d| {
                                let (badge_txt, badge_col, badge_ink) = match anki_raw_status {
                                    Some(hanstat::anki::Status::Learning) => {
                                        ("Anki Learning", app_th.peach, app_th.peach_ink)
                                    }
                                    _ => ("Anki New", app_th.blue, app_th.blue_ink),
                                };
                                d.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(5.0))
                                        .bg(with_alpha(badge_col, 0.16))
                                        .border_1()
                                        .border_color(with_alpha(badge_col, 0.40))
                                        .text_size(px((pctx.read_fs * 0.78).max(10.5)))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(badge_ink)
                                        .child(pctx.text(ix, 5000, " ", badge_txt)),
                                )
                            },
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .when(own_line, |d| d.justify_end())
                        .items_center()
                        .when(pop_cfg.shows("known"), |slot| slot.child(match known_state {
                            WordKnownState::Unknown => action(("pop-known", id_base + gi), Icon::KnownWord, false, rth.text(), true, rth)
                                .tooltip(tip("Mark word as Known (A)", app_th.dark))
                                .on_click({
                                    let app_c = pctx.app_ent.clone();
                                    move |_, _, cx| {
                                        app_c.update(cx, |this, cx| {
                                            this.mark_word_known_for(
                                                &word_for_known,
                                                lang_for_word,
                                                cx,
                                            );
                                            this.notify_dict_popup(cx);
                                        });
                                    }
                                })
                                .into_any_element(),
                            WordKnownState::RemovableKnown => action(("pop-unknown", id_base + gi), Icon::KnownWord, true, rth.accent(), true, rth)
                                .tooltip(tip("Remove from known vocabulary (A)", app_th.dark))
                                .on_click({
                                    let app_c = pctx.app_ent.clone();
                                    move |_, _, cx| {
                                        app_c.update(cx, |this, cx| {
                                            this.mark_word_unknown(
                                                &word_for_unknown,
                                                lang_for_word,
                                                cx,
                                            );
                                            this.notify_dict_popup(cx);
                                        });
                                    }
                                })
                                .into_any_element(),
                            WordKnownState::FromAnki(st) => action(("pop-known-anki", id_base + gi), Icon::KnownWord, true, if st == hanstat::anki::Status::Young { app_th.teal_ink } else { app_th.green_ink }, false, rth)
                                .tooltip(tip(
                                    format!("Known in Anki ({})", st.label()),
                                    app_th.dark,
                                ))
                                .into_any_element(),
                        }))
                        .when(pop_cfg.shows("name"), |slot| slot.child(
                            action(("pop-name", id_base + gi), Icon::ProperName, is_name_active, if is_name_active { rth.accent() } else { rth.text() }, true, rth)
                                .tooltip(tip(
                                    if is_name_active {
                                        "Marked as character Name / term — click to remove"
                                    } else {
                                        "Force word as a character Name / proper term"
                                    },
                                    app_th.dark,
                                ))
                                .on_click({
                                    let app_c = pctx.app_ent.clone();
                                    move |_, _, cx| {
                                        app_c.update(cx, |this, cx| {
                                            this.toggle_word_name(&word_for_name, lang_for_word, cx);
                                            this.notify_dict_popup(cx);
                                        });
                                    }
                                }),
                        ))
                        .when(pop_cfg.shows("save"), |slot| slot.child({
                            let saved = app.saved_words.contains(&g.book_word);
                            let saving = app.saving_words.contains(&g.book_word);
                            let app_c = pctx.app_ent.clone();
                            let (label, tint) = if saved {
                                ("Saved to word list — click to unsave", rth.accent())
                            } else if saving {
                                ("Updating saved words…", rth.muted())
                            } else {
                                ("Save word to this book for CSV export", rth.text())
                            };
                            action(("pop-save-word", id_base + gi), Icon::SaveWord, saved, tint, !saving, rth)
                                .tooltip(tip(label, app_th.dark))
                                .when(!saving, |b| {
                                    b.cursor(CursorStyle::PointingHand).on_click(
                                        move |_, _, cx| {
                                            app_c.update(cx, |this, cx| {
                                                this.save_popup_word(level, gi, cx)
                                            });
                                        },
                                    )
                                })
                        }))
                        .when(pop_cfg.shows("history"), |slot| slot.child({
                            let word=g.book_word.clone();
                            let entity=pctx.app_ent.clone();
                            action(("popup-timeline", id_base + gi), Icon::WordHistory, false, rth.text(), true, rth)
                                .tooltip(tip("Word history", app_th.dark))
                                .on_click(move |_, _, cx| {
                                    entity.update(cx, |app, cx| {
                                        crate::views::progress::vocabulary::open(
                                            app,
                                            lang_for_word,
                                            Some(word.clone()),
                                            cx,
                                        );
                                    })
                                })
                        }))
                        .when(pop_cfg.shows("card") && ((pop_cfg.anki.enabled && configured) || app.store.settings.review), |d| {
                            let own_cards =
                                app.cards_go(lang_for_word) != Some(hanstat_review::make::Goes::Anki);
                            let group_for_anki = g.clone();
                            let unlisted_key = g.book_word.clone();
                            let cloze_for_anki = crate::dict_popup::extract_surrounding_cloze_for_lang(
                                &pctx.para_excerpt,
                                pctx.source_byte_start,
                                &g.written,
                                lang_for_word,
                                &lookup.highlight_byte_ranges,
                            );
                            let title_for_anki = pctx.book_title.clone();
                            let freq_titles_for_anki = pctx.installed_freq_titles.clone();
                            let chapter_for_anki = pctx.source_chapter_idx;
                            let para_for_anki = pctx.source_para_idx;
                            let anki_profile = pop_cfg.anki.profile(lang_for_word);
                            let allow_dups = anki_profile.allow_duplicates;
                            let quick_add = anki_profile.quick_add;
                            let scope_noun = anki_profile.duplicate_scope.location_noun();
                            let anki_state =
                                app.popup_anki_state(&g.book_word, &g.headword, lang_for_word);
                            let w_browse = if !g.headword.is_empty() {
                                g.headword.clone()
                            } else {
                                g.book_word.clone()
                            };
                            let app_c = pctx.app_ent.clone();
                            let byte_for_card = pctx.source_byte_start;
                            let add_action = std::rc::Rc::new(
                                move |force_dup: bool,
                                      preview: bool,
                                      at: gpui::Point<Pixels>,
                                      cx: &mut gpui::App| {
                                    app_c.update(cx, |this, cx| {
                                        let (typed_r, typed_d) = if group_for_anki.unlisted {
                                            this.popup_unlisted_typed
                                                .get(&unlisted_key)
                                                .cloned()
                                                .unwrap_or_default()
                                        } else {
                                            (String::new(), String::new())
                                        };
                                        let data = crate::dict_popup::anki_card_data_from_group(
                                            &group_for_anki,
                                            lang_for_word,
                                            typed_r,
                                            typed_d,
                                            freq_titles_for_anki.clone(),
                                            cloze_for_anki.clone(),
                                            title_for_anki.clone(),
                                        );
                                        if own_cards {
                                            let card = this.card_of(
                                                data,
                                                chapter_for_anki,
                                                para_for_anki,
                                                byte_for_card,
                                            );
                                            if preview {
                                                this.preview_card(card, cx);
                                            } else {
                                                this.make_card(card, Some(at), cx);
                                            }
                                            return;
                                        }
                                        let picture = this.card_picture(
                                            lang_for_word,
                                            chapter_for_anki,
                                            para_for_anki,
                                        );
                                        if preview {
                                            this.open_anki_card_preview(
                                                data,
                                                chapter_for_anki,
                                                para_for_anki,
                                                picture,
                                                cx,
                                            );
                                        } else {
                                            this.anki_connect_add_lookup(
                                                data,
                                                chapter_for_anki,
                                                para_for_anki,
                                                picture,
                                                force_dup,
                                                cx,
                                            );
                                        }
                                    });
                                },
                            );
                            let app_browse = pctx.app_ent.clone();
                            if own_cards {
                                use crate::app::popup_cards::CardState;
                                return d.child(
                                    match app.card_state(&g.book_word, &g.headword, lang_for_word) {
                                        CardState::CanAdd => {
                                            let asked = app.review.ask.as_ref().is_some_and(|a| {
                                                a.card.is_of(&g.book_word, &g.headword)
                                            });
                                            action(("pop-card", id_base + gi), Icon::AddCard, false, rth.text(), true, rth)
                                                .when(asked, |b| b.bg(with_alpha(app_th.mauve, 0.2)))
                                                .when(app.review.ask.is_none(), |b| {
                                                    b.tooltip(tip("Make a card (Shift+click to change it first)", app_th.dark))
                                                })
                                                .on_click(move |ev: &gpui::ClickEvent, _, cx| {
                                                    add_action(false, ev.modifiers().shift, ev.position(), cx);
                                                })
                                                .into_any_element()
                                        }
                                        CardState::Adding => action(("pop-card-adding", id_base + gi), Icon::AddCard, false, with_alpha(rth.muted(), 0.7), false, rth)
                                            .tooltip(tip("Making the card…", app_th.dark))
                                            .into_any_element(),
                                        CardState::There(note) => action(("pop-card-there", id_base + gi), Icon::Confirm, false, app_th.green_ink, true, rth)
                                            .tooltip(tip("This word has a card. Click to open it", app_th.dark))
                                            .on_click(move |_, _, cx| {
                                                app_browse.update(cx, |this, cx| this.edit_card(note, cx));
                                            })
                                            .into_any_element(),
                                    },
                                );
                            }
                            d.child(match anki_state {
                                PopupAnkiState::CanAdd => {
                                    let add = add_action.clone();
                                    action(("pop-anki", id_base + gi), Icon::AddCard, false, rth.text(), true, rth)
                                        .tooltip(tip(
                                            if quick_add {
                                                "Add word to Anki (Shift+click to preview & edit fields)"
                                            } else {
                                                "Preview & add word to Anki"
                                            },
                                            app_th.dark,
                                        ))
                                        .on_click(move |ev: &gpui::ClickEvent, _, cx| {
                                            let open_prev = !quick_add || ev.modifiers().shift;
                                            add(false, open_prev, ev.position(), cx);
                                        })
                                        .into_any_element()
                                }
                                PopupAnkiState::Adding => action(("pop-anki-adding", id_base + gi), Icon::AddCard, false, with_alpha(rth.muted(), 0.7), false, rth)
                                    .tooltip(tip("Adding to Anki…", app_th.dark))
                                    .into_any_element(),
                                PopupAnkiState::Duplicate if allow_dups => {
                                    let add = add_action.clone();
                                    action(("pop-anki-dup-add", id_base + gi), Icon::AddCard, false, app_th.teal_ink, true, rth)
                                        .tooltip(tip(
                                            format!("Already in {scope_noun} — click to add another card (Shift+click to preview)"),
                                            app_th.dark,
                                        ))
                                        .on_click(move |ev: &gpui::ClickEvent, _, cx| {
                                            add(true, !quick_add || ev.modifiers().shift, ev.position(), cx);
                                        })
                                        .into_any_element()
                                }
                                PopupAnkiState::Duplicate => {
                                    let add = add_action.clone();
                                    action(("pop-anki-dup", id_base + gi), Icon::Confirm, false, with_alpha(rth.muted(), 0.7), true, rth)
                                        .tooltip(tip(
                                            format!("Already in {scope_noun} — click to view in Anki, Shift+click to add anyway"),
                                            app_th.dark,
                                        ))
                                        .on_click(move |ev: &gpui::ClickEvent, _, cx| {
                                            if ev.modifiers().shift {
                                                add(true, !quick_add, ev.position(), cx);
                                            } else {
                                                app_browse.update(cx, |this, cx| {
                                                    this.open_anki_gui_browse(w_browse.clone(), cx);
                                                });
                                            }
                                        })
                                        .into_any_element()
                                }
                                PopupAnkiState::Added => {
                                    let add = add_action.clone();
                                    action(("pop-anki-added", id_base + gi), Icon::Confirm, false, app_th.green_ink, true, rth)
                                        .tooltip(tip(
                                            if allow_dups {
                                                "Added to Anki — click to view in Anki Browser, Shift+click to add another"
                                            } else {
                                                "Added to Anki — click to view in Anki Browser, Shift+click to add anyway"
                                            },
                                            app_th.dark,
                                        ))
                                        .on_click(move |ev: &gpui::ClickEvent, _, cx| {
                                            if ev.modifiers().shift {
                                                add(true, !quick_add, ev.position(), cx);
                                            } else {
                                                app_browse.update(cx, |this, cx| {
                                                    this.open_anki_gui_browse(w_browse.clone(), cx);
                                                });
                                            }
                                        })
                                        .into_any_element()
                                }
                            })
                        }),
                );

            let mut badges = div().flex().flex_wrap().items_center().gap(px(5.0));
            let badge_part = Cell::new(7000);
            let badge = |label: String, tint: Hsla, ink: Hsla| {
                let part = badge_part.get();
                badge_part.set(part + 1);
                let before = if part == 7000 { "\n" } else { " " };
                pill_shell(tint, ink, rth.dark).child(pctx.text(ix, part, before, label))
            };
            let mut any_badge = false;
            if !pop_cfg.show_levels {
                // Level pills turned off in the popup settings.
            } else if lang_for_word.is_ko() {
                if let Some(lvl) = hanstat::korean::curriculum_level(&g.headword) {
                    badges = badges.child(
                        div()
                            .id(("pop-lvl", id_base + gi * 16))
                            .tooltip(tip(
                                "National Institute of Korean Language curriculum",
                                rth.dark,
                            ))
                            .child(badge(format!("NIKL {lvl}"), rth.accent(), rth.accent())),
                    );
                    any_badge = true;
                }
            } else if lang_for_word.is_ja() {
                if let Some((lvl, approx)) = hanstat::japanese::level_or_frequency_band(&g.headword)
                {
                    let (tooltip_text, label) = if approx {
                        (
                            "Approximate level (≈ by frequency, Jiten Novel)",
                            format!("≈ {}", hanstat::japanese::level_name(lvl)),
                        )
                    } else {
                        (
                            "JLPT level from Jonathan Waller's unofficial lists",
                            format!("JLPT {}", hanstat::japanese::level_name(lvl)),
                        )
                    };
                    badges = badges.child(
                        div()
                            .id(("pop-lvl", id_base + gi * 16))
                            .tooltip(tip(tooltip_text, rth.dark))
                            .child(badge(label, rth.accent(), rth.accent())),
                    );
                    any_badge = true;
                }
            } else if lang_for_word.is_latin() {
                if let Some(curr) =
                    hanstat_reading_core::vocab::Curriculum::for_european(lang_for_word)
                    && let Some(lvl) = hanstat_reading_core::vocab::word_level(curr, &g.headword)
                {
                    let label = format!("≈ CEFR {}", hanstat_reading_core::vocab::cefr_name(lvl));
                    badges = badges.child(
                        div()
                            .id(("pop-lvl", id_base + gi * 16))
                            .tooltip(tip(
                                "Frequency-calibrated CEFR band (CC BY-SA 4.0)",
                                rth.dark,
                            ))
                            .child(badge(label, rth.accent(), rth.accent())),
                    );
                    any_badge = true;
                }
            } else {
                for (li, ll) in level_lists.iter().enumerate() {
                    if let Some(n) = ll.level(&g.headword) {
                        let (list_name, lvl_str) = ll.parts(n);
                        badges = badges.child(
                            div()
                                .id(("pop-lvl", id_base + gi * 16 + li))
                                .tooltip(tip(ll.name(), rth.dark))
                                .child(badge(
                                    format!("{list_name} {lvl_str}"),
                                    rth.accent(),
                                    rth.accent(),
                                )),
                        );
                        any_badge = true;
                    }
                }
            }
            if pop_cfg.shows("grammar") && !g.trace.is_empty() {
                if lang_for_word.is_ko() {
                    let gkey = format!("ko-gram/{level}/{gi}");
                    let gram_open = app.popup_open_folds.get(&gkey).copied().unwrap_or(false);
                    let chain = hanstat_reading_core::ko_grammar::format_trace_chain(&g.trace);
                    let app_c_badge = pctx.app_ent.clone();
                    let app_c_btn = pctx.app_ent.clone();
                    let hover_bg = with_alpha(rth.accent(), 0.16);
                    badges = badges
                        .child(
                            div()
                                .id(("pop-ko-trace", id_base + gi))
                                .cursor(CursorStyle::PointingHand)
                                .tooltip(tip(
                                    if gram_open {
                                        "Hide conjugation & grammar explanation"
                                    } else {
                                        "Explain conjugation & grammar"
                                    },
                                    app_th.dark,
                                ))
                                .on_click(move |_, _, cx| {
                                    app_c_badge.update(cx, |this, cx| {
                                        if this.popup_has_selection() {
                                            return;
                                        }
                                        this.toggle_korean_grammar(level, gi, cx);
                                    });
                                })
                                .child(badge(chain, rth.accent(), rth.accent())),
                        )
                        .child(
                            div()
                                .id(("pop-ko-explain", id_base + gi))
                                .size(px(22.0))
                                .flex_none()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.bg(hover_bg))
                                .tooltip(tip(
                                    if gram_open {
                                        "Hide grammar explanation"
                                    } else {
                                        "Explain conjugation & grammar"
                                    },
                                    app_th.dark,
                                ))
                                .on_click(move |_, _, cx| {
                                    app_c_btn.update(cx, |this, cx| {
                                        if this.popup_has_selection() {
                                            return;
                                        }
                                        this.toggle_korean_grammar(level, gi, cx);
                                    });
                                })
                                .child(icon(
                                    Icon::Grammar,
                                    14.5,
                                    gram_open,
                                    if gram_open {
                                        rth.accent()
                                    } else {
                                        rth.subtle()
                                    },
                                )),
                        );
                } else {
                    badges = badges.child(badge(g.trace.join(" ← "), rth.accent(), rth.accent()));
                }
                any_badge = true;
            }
            for (label, slot) in
                pop_cfg.frequency_badges(&g.freqs_full, &pctx.installed_freq_titles)
            {
                let (tint, ink) = rth.frequency_badge_colors(slot);
                badges = badges.child(badge(label, tint, ink).whitespace_normal());
                any_badge = true;
            }
            let group_meta = lookup.meta.get(gi);
            let counts_str = group_meta.and_then(|m| m.counts_line.clone()).or_else(|| {
                pop_cfg
                    .show_counts
                    .then(|| {
                        let key = if lang_for_word.is_ja() {
                            &g.book_word
                        } else {
                            &g.headword
                        };
                        let in_book = book_counts.and_then(|c| c.get(key)).map(|c| c.0);
                        let in_lib = lib_counts.and_then(|c| c.get(key));
                        crate::dict_popup::counts_line(in_book, in_lib)
                    })
                    .flatten()
            });
            let mut meta_parts: Vec<String> = Vec::new();
            let mut meta_tip: Option<String> = None;
            if let Some(cs) = counts_str {
                meta_parts.push(cs);
            }
            if pop_cfg.show_lookups
                && let Some((count, first, last)) = group_meta.and_then(|m| m.lookup_stats)
                && count >= 2
            {
                meta_tip = Some(format!(
                    "First looked up on {}, last on {}. Popups shown for 1s count.",
                    rs::date_of(first),
                    rs::date_of(last)
                ));
                meta_parts.push(format!("Looked up {count}×"));
            }
            let has_meta = !meta_parts.is_empty();
            let show_forms = pop_cfg.shows("forms") && !g.forms.is_empty();
            if show_forms || any_badge || has_meta {
                let mut hdr_col = div().flex().flex_col().gap(px(5.0)).child(header);
                if show_forms {
                    hdr_col = hdr_col.child(
                        div()
                            .id(("pop-forms", id_base + gi))
                            .w_full()
                            .text_size(px((pctx.pop_fs * 1.12).round()))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rth.subtle())
                            .tooltip(tip(
                                "Other written forms (Traditional / Simplified / variants)",
                                rth.dark,
                            ))
                            .child(pctx.text(ix, 6000, "\n", g.forms.join(" · "))),
                    );
                }
                if any_badge {
                    hdr_col = hdr_col.child(badges);
                }
                if has_meta {
                    let meta_str = meta_parts.join(" · ");
                    let tip_str = meta_tip.unwrap_or_else(|| {
                        "Occurrences in this book and across your Library".to_owned()
                    });
                    hdr_col = hdr_col.child(
                        div()
                            .id(("pop-meta-line", id_base + gi))
                            .text_size(gpui::rems(11.0 / 16.0))
                            .text_color(rth.muted())
                            .tooltip(tip(tip_str, rth.dark))
                            .child(pctx.text(ix, 9000, "\n", meta_str)),
                    );
                }
                header = hdr_col;
            }

            div()
                .w_full()
                .min_w_0()
                .pb(px(4.0))
                .when(gi > 0 && pop_cfg.shows("dividers"), |d| {
                    d.mt(px(6.0))
                        .pt(px(10.0))
                        .border_t_1()
                        .border_color(rth.border())
                })
                .child(header)
                .into_any_element()
        }

        PopupRow::UnlistedBox { gi } => {
            let Some(g) = lookup.groups.get(*gi) else {
                return div().into_any_element();
            };
            let mut unlisted_box = div()
                .w_full()
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(with_alpha(rth.muted(), if rth.dark { 0.12 } else { 0.08 }))
                .border_1()
                .border_color(rth.border())
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(rth.subtle())
                        .child(pctx.text(
                            ix,
                            0,
                            "\n",
                            if app.store.settings.review {
                                "Not in your dictionaries. Enter an optional reading & definition:"
                            } else {
                                "Not in your dictionaries. Enter an optional reading & definition for Anki:"
                            },
                        )),
                );
            if app.popup_unlisted_word == g.book_word {
                unlisted_box = unlisted_box
                    .child(app.popup_unlisted_reading_input.clone())
                    .child(app.popup_unlisted_def_input.clone());
            }
            div()
                .w_full()
                .pb(px(6.0))
                .child(unlisted_box)
                .into_any_element()
        }

        PopupRow::KoreanGrammar { gi } => {
            let gi = *gi;
            let gkey = format!("ko-gram/{level}/{gi}");
            let Some(card) = app.popup_ko_grammar.get(&gkey) else {
                return div().into_any_element();
            };
            let title_fs = (pctx.pop_fs * 0.80).round().max(10.5);
            let body_fs = (pctx.pop_fs * 0.88).round().max(11.0);
            let body_lh = (body_fs * 1.38).round();
            let meta_fs = (pctx.pop_fs * 0.78).round().max(10.0);
            let app_close = pctx.app_ent.clone();
            let close_hover = with_alpha(rth.muted(), 0.16);

            let mut box_col = div()
                .w_full()
                .p(px(9.0))
                .rounded(px(8.0))
                .bg(with_alpha(rth.accent(), if rth.dark { 0.09 } else { 0.06 }))
                .border_1()
                .border_color(with_alpha(rth.accent(), if rth.dark { 0.28 } else { 0.22 }))
                .flex()
                .flex_col()
                .gap(px(7.0))
                .font_family(pctx.popup_font.clone())
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(px(title_fs))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.accent())
                                .child(icon(Icon::Grammar, 13.0, true, rth.accent()))
                                .child("Conjugation & Grammar"),
                        )
                        .child(
                            div()
                                .id(("pop-ko-gram-close", id_base + gi))
                                .size(px(20.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.bg(close_hover))
                                .tooltip(tip("Close grammar explanation", app_th.dark))
                                .on_click(move |_, _, cx| {
                                    app_close.update(cx, |this, cx| {
                                        this.toggle_korean_grammar(level, gi, cx);
                                    });
                                })
                                .child(icon(Icon::Close, 12.0, false, rth.muted())),
                        ),
                );

            if !card.steps.is_empty() {
                let mut chain = div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(4.0))
                    .gap_y(px(3.0))
                    .px(px(7.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .bg(with_alpha(rth.muted(), if rth.dark { 0.12 } else { 0.08 }))
                    .text_size(px(body_fs));
                chain = chain.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .child(pctx.text(ix, 10, "\n", card.headword.clone())),
                );
                for (si, step) in card.steps.iter().enumerate() {
                    let is_last = si + 1 == card.steps.len();
                    chain = chain.child(div().text_color(rth.muted()).child("→")).child(
                        div()
                            .font_weight(if is_last {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if is_last { rth.accent() } else { rth.text() })
                            .child(pctx.text(ix, 20 + si * 2, " ", step.to.clone())),
                    );
                    if !step.label.is_empty() {
                        chain = chain.child(
                            div()
                                .text_size(px(meta_fs))
                                .text_color(rth.subtle())
                                .child(format!("({})", step.label)),
                        );
                    }
                }
                box_col = box_col.child(chain);
            } else if !card.surface.is_empty() && card.surface != card.headword {
                box_col = box_col.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(4.0))
                        .px(px(7.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(with_alpha(rth.muted(), if rth.dark { 0.12 } else { 0.08 }))
                        .text_size(px(body_fs))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.text())
                                .child(pctx.text(ix, 10, "\n", card.headword.clone())),
                        )
                        .child(div().text_color(rth.muted()).child("→"))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.accent())
                                .child(pctx.text(ix, 12, " ", card.surface.clone())),
                        ),
                );
            }

            for (ni, item) in card.notes.iter().enumerate() {
                let n = &item.note;
                let mut note_col =
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .when(ni > 0, |d| {
                            d.pt(px(6.0))
                                .border_t_1()
                                .border_color(with_alpha(rth.border(), 0.65))
                        });

                let mut head = div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(5.0));

                let first_query = item.dict_glosses.first().map(|d| d.query.clone());
                let pill_el = pill_shell(rth.accent(), rth.accent(), rth.dark).child(pctx.text(
                    ix,
                    100 + ni * 10,
                    "\n",
                    n.label.clone(),
                ));
                if let Some(q) = first_query
                    && level < 2
                {
                    let app_c = pctx.app_ent.clone();
                    head = head.child(
                        div()
                            .id(("pop-ko-note-pill", id_base + gi * 64 + ni))
                            .cursor(CursorStyle::PointingHand)
                            .tooltip(tip(
                                format!("Open full dictionary entry for {q}"),
                                app_th.dark,
                            ))
                            .on_click(move |ev: &gpui::ClickEvent, _, cx| {
                                let pos = ev.position();
                                app_c.update(cx, |this, cx| {
                                    if this.popup_has_selection() {
                                        return;
                                    }
                                    this.open_child_popup(level, &q, 0, None, true, false, pos, cx);
                                });
                            })
                            .child(pill_el),
                    );
                } else {
                    head = head.child(pill_el);
                }

                head = head
                    .child(
                        div()
                            .text_size(px(body_fs))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rth.text())
                            .child(pctx.text(ix, 100 + ni * 10 + 1, " ", n.short_gloss.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(meta_fs))
                            .text_color(rth.muted())
                            .child(format!("· {}", n.category)),
                    );

                if let Some(lvl) = n.nikl_level {
                    head = head.child(
                        pill_shell(app_th.teal, app_th.teal_ink, rth.dark)
                            .child(format!("NIKL {lvl}")),
                    );
                }

                note_col = note_col.child(head).child(
                    div()
                        .text_size(px(body_fs))
                        .line_height(px(body_lh))
                        .text_color(rth.text())
                        .child(pctx.text(ix, 100 + ni * 10 + 2, "\n", n.explanation.clone())),
                );

                for (di, dg) in item.dict_glosses.iter().enumerate() {
                    let q_open = dg.query.clone();
                    let app_c = pctx.app_ent.clone();
                    let mut excerpt = div()
                        .id(("pop-ko-dict-gloss", id_base + gi * 256 + ni * 8 + di))
                        .w_full()
                        .pl(px(7.0))
                        .mt(px(1.0))
                        .border_l_2()
                        .border_color(with_alpha(rth.accent(), 0.35))
                        .text_size(px(meta_fs))
                        .line_height(px((meta_fs * 1.4).round()))
                        .text_color(rth.subtle())
                        .child(pctx.text(
                            ix,
                            100 + ni * 10 + 4 + di,
                            "\n",
                            format!("{} ({}): {}", dg.dict_title, dg.headword, dg.summary),
                        ));
                    if level < 2 {
                        excerpt = excerpt
                            .cursor(CursorStyle::PointingHand)
                            .hover(|s| s.bg(with_alpha(rth.accent(), 0.08)))
                            .rounded(px(3.0))
                            .tooltip(tip(
                                format!("Open full dictionary entry for {}", dg.headword),
                                app_th.dark,
                            ))
                            .on_click(move |ev: &gpui::ClickEvent, _, cx| {
                                let pos = ev.position();
                                app_c.update(cx, |this, cx| {
                                    if this.popup_has_selection() {
                                        return;
                                    }
                                    this.open_child_popup(
                                        level, &q_open, 0, None, true, false, pos, cx,
                                    );
                                });
                            });
                    }
                    note_col = note_col.child(excerpt);
                }

                box_col = box_col.child(note_col);
            }

            div()
                .w_full()
                .min_w_0()
                .pb(px(6.0))
                .child(box_col)
                .into_any_element()
        }

        PopupRow::DictHeader {
            gi,
            ei,
            is_collapsed,
        } => {
            let Some(entry) = lookup.groups.get(*gi).and_then(|g| g.entries.get(*ei)) else {
                return div().into_any_element();
            };
            let gi = *gi;
            let ei = *ei;
            let is_collapsed = *is_collapsed;
            let dt_tog = entry.dict_title.clone();
            let show_name = app.dict_engine.config.show_dict_names;
            let cfg = &app.dict_engine.config;
            if !cfg.shows("fold") {
                return div()
                    .py(px(3.0))
                    .text_size(px(pctx.read_fs))
                    .text_color(rth.accent())
                    .child(pctx.text(ix, 0, "\n", entry.dict_title.clone()))
                    .into_any_element();
            }
            let app_c = pctx.app_ent.clone();
            let bar_el = if show_name {
                section_bar(
                    ("pop-dict-hdr", id_base + gi * 64 + ei),
                    pctx.text(ix, 0, "\n", entry.dict_title.clone()).action(),
                    is_collapsed,
                    rth.accent(),
                    with_alpha(rth.border(), if cfg.shows("dividers") { 0.75 } else { 0.0 }),
                    with_alpha(rth.muted(), 0.14),
                    app_th,
                )
            } else {
                div()
                    .id(("pop-dict-hdr", id_base + gi * 64 + ei))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor(CursorStyle::PointingHand)
                    .child(icon(
                        if is_collapsed {
                            Icon::Next
                        } else {
                            Icon::Expand
                        },
                        11.5,
                        false,
                        rth.subtle(),
                    ))
                    .when(cfg.shows("dividers"), |d| {
                        d.child(div().flex_1().h(px(1.0)).bg(rth.border()))
                    })
            };
            div()
                .w_full()
                .min_w_0()
                .when(show_name, |d| {
                    d.pt(px(if ei == 0 { 2.0 } else { 6.0 })).pb(px(2.0))
                })
                .child(bar_el.on_click(move |_, _, cx| {
                    app_c.update(cx, |this, cx| {
                        // The end of a drag over the bar.
                        if this.popup_has_selection() {
                            return;
                        }
                        this.toggle_popup_dict_collapsed(level, gi, ei, &dt_tog, !is_collapsed, cx);
                    });
                }))
                .into_any_element()
        }

        PopupRow::GlossLine {
            gi,
            ei,
            li,
            is_summary,
            open_now,
            fold_key,
        } => {
            let Some(entry) = lookup.groups.get(*gi).and_then(|g| g.entries.get(*ei)) else {
                return div().into_any_element();
            };
            let Some(line) = entry.lines.get(*li) else {
                return div().into_any_element();
            };
            let prev_kind = li
                .checked_sub(1)
                .and_then(|pi| entry.lines.get(pi))
                .map(|l| l.kind);
            let gi = *gi;
            let ei = *ei;
            let li = *li;
            let is_summary = *is_summary;
            let open_now = *open_now;

            let columns = hanstat_dict::gloss::ListColumns::of(
                entry.lines.iter().map(|l| (l.depth, l.marker.as_str())),
            );
            let indent = columns.indent(line.depth) * pctx.pop_fs;

            // Lines composed solely of tag pills (e.g. Jitendex `[exp] [adjective]` or
            // `[1-dan] [transitive]`) render as compact rounded mini-chips.
            let is_pill_row = !is_summary && gloss_pills_only(line);

            if is_pill_row {
                let chip_fs = (pctx.pop_fs * 0.78).round().max(10.0);
                let chip_lh = (chip_fs * 1.25).round();
                let mut chips = div()
                    .id(("pop-gl", (level << 40) | (gi << 26) | (ei << 14) | li))
                    .w_full()
                    .min_w_0()
                    .pl(px(indent))
                    .when(li > 0, |d| d.pt(px(4.0)))
                    .pb(px(3.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.0))
                    .font_family(pctx.popup_font.clone());
                let spans = &line.spans;
                let mut si = 0usize;
                let mut first_chip = true;
                while si < spans.len() {
                    let first = &spans[si];
                    if first.pill == GlossPill::None {
                        si += 1;
                        continue;
                    }
                    let mut sj = si;
                    let mut label = String::new();
                    while sj < spans.len()
                        && spans[sj].pill == first.pill
                        && spans[sj].pill_id == first.pill_id
                    {
                        label.push_str(spans[sj].text.trim());
                        sj += 1;
                    }
                    if !label.is_empty() {
                        let (bg, fg) = gloss_pill_colors(first, rth, app_th);
                        let is_lookupable_chip = level < 2
                            && app.dict_engine.config.shows("nested")
                            && matches!(
                                first.pill,
                                GlossPill::Own
                                    | GlossPill::Variant
                                    | GlossPill::Simplified
                                    | GlossPill::Traditional
                            );
                        let before = if first_chip { "\n" } else { " " };
                        first_chip = false;
                        let mut chip_content = pctx.text(ix, si, before, label);
                        if is_lookupable_chip {
                            chip_content =
                                chip_content.lookup(entry.dict_idx, Vec::new(), false, true);
                        }
                        chips = chips.child(
                            div()
                                .px(px(5.5))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(bg)
                                .text_color(fg)
                                .text_size(px(chip_fs))
                                .line_height(px(chip_lh))
                                .font_weight(FontWeight::MEDIUM)
                                .child(chip_content),
                        );
                    }
                    si = sj;
                }
                return chips.into_any_element();
            }

            let GlossText {
                text: buf,
                highlights,
                links,
                arrow: arrow_len,
            } = gloss_text(line, is_summary, open_now, rth, app_th);

            if buf.trim().is_empty() {
                return div().into_any_element();
            }

            let (row_fs, row_lh) = gloss_line_size(line, pctx.pop_fs, pctx.body_lh);
            let is_callout = matches!(line.kind, GlossLineKind::Example | GlossLineKind::Note);
            let (top_pad, bot_pad) = gloss_line_gaps(line, prev_kind);

            let nested = app.dict_engine.config.shows("nested");
            let track_hover = nested && !is_summary && level < 2;
            let marked = line.depth > 0 && !line.marker.is_empty();
            let mut text_el = pctx
                .piece(ix, 1, if marked { " " } else { "\n" }, arrow_len, buf)
                .highlights(highlights)
                .lookup(
                    entry.dict_idx,
                    if nested { links } else { Vec::new() },
                    line.kind == GlossLineKind::Example,
                    track_hover,
                );
            if is_summary {
                text_el = text_el.action();
            }

            let mut row_div = div()
                .id(("pop-gl", (level << 40) | (gi << 26) | (ei << 14) | li))
                .w_full()
                .min_w_0()
                .pl(px(indent))
                .when(top_pad > 0.0, |d| d.pt(px(top_pad)))
                .pb(px(bot_pad))
                .flex()
                .items_start()
                .gap(px(4.0))
                .cursor(CursorStyle::IBeam)
                .font_family(pctx.popup_font.clone())
                .text_size(px(row_fs))
                .line_height(px(row_lh))
                .text_color(if line.kind == GlossLineKind::Footer {
                    rth.muted()
                } else {
                    rth.text()
                });

            if line.depth > 0 {
                let marker_col = if line.marker == "•" {
                    rth.muted()
                } else {
                    rth.accent()
                };
                row_div = row_div.child(
                    div()
                        .w(px(columns.column(line.depth) * pctx.pop_fs - 4.0))
                        .flex_none()
                        .whitespace_nowrap()
                        .font_weight(if line.marker == "•" {
                            FontWeight::NORMAL
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .text_color(marker_col)
                        .when(marked, |d| {
                            d.child(pctx.text(ix, 0, "\n", line.marker.clone()))
                        }),
                );
            }

            let content_el = if is_callout {
                let bar_col = match line.kind {
                    GlossLineKind::Example => {
                        with_alpha(app_th.teal, if rth.dark { 0.50 } else { 0.42 })
                    }
                    _ => with_alpha(rth.accent(), if rth.dark { 0.42 } else { 0.34 }),
                };
                div()
                    .flex_1()
                    .min_w_0()
                    .pl(px(7.0))
                    .border_l_2()
                    .border_color(bar_col)
                    .child(text_el)
            } else {
                div().flex_1().min_w_0().child(text_el)
            };

            if is_summary {
                row_div =
                    row_div.child(div().h(px(row_lh)).flex_none().flex().items_center().child(
                        icon(
                            if open_now { Icon::Expand } else { Icon::Next },
                            11.5,
                            false,
                            rth.accent(),
                        ),
                    ));
            }

            row_div = row_div.child(content_el);

            if let Some(fk) = fold_key.clone() {
                let app_c = pctx.app_ent.clone();
                row_div = row_div
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(with_alpha(rth.accent(), 0.08)))
                    .rounded(px(4.0))
                    .on_click(move |_, _, cx| {
                        app_c.update(cx, |this, cx| {
                            if this.popup_has_selection() {
                                return;
                            }
                            this.popup_open_folds.insert(fk.clone(), !open_now);
                            this.popup_layout_rev[level.min(2)] =
                                this.popup_layout_rev[level.min(2)].wrapping_add(1);
                            this.notify_dict_popup(cx);
                        });
                    });
            }

            row_div.into_any_element()
        }

        PopupRow::ShowMoreLines {
            gi,
            ei,
            expand_key,
            hidden_remaining,
        } => {
            let ek = expand_key.clone();
            let hidden = *hidden_remaining;
            let app_c = pctx.app_ent.clone();
            div()
                .w_full()
                .pb(px(4.0))
                .child(
                    div()
                        .id(("pop-more-lines", level * 4096 + *gi * 64 + *ei))
                        .mt(px(2.0))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(6.0))
                        .bg(with_alpha(rth.muted(), 0.12))
                        .hover(|s| s.bg(with_alpha(rth.muted(), 0.22)))
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(11.0 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rth.subtle())
                        .on_click(move |_, _, cx| {
                            app_c.update(cx, |this, cx| {
                                this.popup_open_folds.insert(ek.clone(), true);
                                this.popup_layout_rev[level.min(2)] =
                                    this.popup_layout_rev[level.min(2)].wrapping_add(1);
                                this.notify_dict_popup(cx);
                            });
                        })
                        .child(format!(
                            "Show {hidden} more {}",
                            if hidden == 1 { "line" } else { "lines" }
                        )),
                )
                .into_any_element()
        }

        PopupRow::ShowMoreGroups { more } => {
            let more = *more;
            let app_c = pctx.app_ent.clone();
            div()
                .w_full()
                .pt(px(4.0))
                .child(
                    div()
                        .id(("pop-show-more-groups", level))
                        .w_full()
                        .py(px(5.0))
                        .rounded(px(7.0))
                        .bg(with_alpha(rth.muted(), 0.12))
                        .hover(|s| s.bg(with_alpha(rth.muted(), 0.22)))
                        .cursor(CursorStyle::PointingHand)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rth.subtle())
                        .on_click(move |_, _, cx| {
                            app_c.update(cx, |this, cx| {
                                this.expand_all_popup_groups(cx);
                            });
                        })
                        .child(format!(
                            "Show {more} more {}",
                            if more == 1 { "match" } else { "matches" }
                        )),
                )
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Lang, popup_spoken_text};
    use crate::dict_popup::PopupGroup;

    fn sample_group(
        headword: &str,
        raw_reading: &str,
        reading_tones: Vec<(&str, u8)>,
    ) -> PopupGroup {
        PopupGroup {
            headword: headword.to_owned(),
            book_word: headword.to_owned(),
            form: headword.to_owned(),
            written: headword.to_owned(),
            raw_reading: raw_reading.to_owned(),
            scripts_simp: None,
            scripts_trad: None,
            unlisted: false,
            forms: Vec::new(),
            pron: Vec::new(),
            pitch: Vec::new(),
            gender: None,
            trace: Vec::new(),
            reading_tones: reading_tones
                .into_iter()
                .map(|(s, t)| (s.to_owned(), t))
                .collect(),
            freqs_full: Vec::new(),
            entries: Vec::new(),
        }
    }

    #[test]
    fn popup_spoken_text_prefers_kana_for_japanese_and_headword_elsewhere() {
        let ja = sample_group("今日", "きょう", vec![("きょう", 0)]);
        assert_eq!(popup_spoken_text(&ja, Lang::Ja), "きょう");

        let ja_tones_only = sample_group("橋", "", vec![("はし", 0)]);
        assert_eq!(popup_spoken_text(&ja_tones_only, Lang::Ja), "はし");

        let ja_kana_headword = sample_group("ありがとう", "", vec![]);
        assert_eq!(popup_spoken_text(&ja_kana_headword, Lang::Ja), "ありがとう");

        let zh = sample_group("学校", "xue2 xiao4", vec![("xué", 2), ("xiào", 4)]);
        assert_eq!(popup_spoken_text(&zh, Lang::Zh), "学校");

        let en = sample_group("evening", "", vec![]);
        assert_eq!(popup_spoken_text(&en, Lang::En), "evening");
    }
}
