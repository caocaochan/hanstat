//! Vocabulary Manager modal with full 6-language support:
//! 1. Known words (Overview: combined totals, Anki status link, Traditional↔Simplified matching for Chinese)
//! 2. Vocabulary levels (Chinese curriculum selector: HSK 3.0 2025, HSK 3.0 2021, HSK 2.0 2012, TOCFL 2024;
//!    Korean NIKL 1–6; Japanese JLPT N5–N1; CEFR A1–C2)
//! 3. Imported lists (multi-file import via canonical parser + Remove per list)
//! 4. Manually marked (full scrollable list, Quick Add input, two-step Clear all, AND
//!    Marked Unknown section with restore chips)
//! 5. Learned from reading (books marked read with unmark + rule link + paginated words learned +
//!    Taken-back / excluded words restore)
//! 6. Looked up (full list, min-count filter, hide-known toggle, + Known, Forget)
//! 7. Notes & passages of all books (`views/notes.rs`)
//! 8. Names & terms (Quick Add input, Export dictionary, two-step Remove all, full list)

use crate::app::{ActiveModal, SettingsPage, VocabPage, YeduApp, ZhCurriculum};
use crate::components::{
    ButtonVariant, bind_nested_uniform_list_scroll, button, card, icon_button, kicker, menu_row,
    pill_badge, popover_surface, segmented_item, segmented_track, text_input, toggle_switch,
    two_step_danger_button,
};
use crate::icons::{Icon, icon};
use crate::store::fmt_int;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{Context, CursorStyle, Div, FontWeight, Window, div, prelude::*, px};
use hanstat::anki;
use hanstat::known;
use hanstat::reading_stats as rs;
use hanstat::{japanese, korean};
use hanstat_reading_core::lang::Lang;

/// Whether `c` renders as a full-width / East Asian wide glyph (~1em) vs a narrower Latin glyph.
fn is_wide_glyph(c: char) -> bool {
    matches!(
        c as u32,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7FF
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x3FFFF
    )
}

/// Conservative logical-pixel width estimate of one removable chip (`[word ×]`),
/// used to pack virtualized `uniform_list` rows tightly like a flow layout
/// without clipping long words or wasting half the card on short CJK words.
fn estimate_chip_width(word: &str, font_size: f32, ui_scale: f32) -> f32 {
    let mut text_w = 0.0_f32;
    for c in word.chars() {
        let em = if is_wide_glyph(c) { 1.05 } else { 0.64 };
        text_w += font_size * em;
    }
    // Left+right padding (18) + inner gap (6) + × icon (11) + border (2) + safety slack (5).
    text_w + (18.0 + 6.0 + 11.0 + 2.0 + 5.0) * ui_scale
}

/// Greedy row-packing of `words` into index ranges that each fit within `max_row_width`.
/// Every non-empty input produces at least one chip per row even if a single word exceeds `max_row_width`.
fn pack_chip_rows(
    words: &[String],
    max_row_width: f32,
    font_size: f32,
    gap: f32,
    ui_scale: f32,
) -> Vec<std::ops::Range<usize>> {
    if words.is_empty() {
        return Vec::new();
    }
    let limit = max_row_width.max(120.0);
    let mut rows = Vec::new();
    let mut row_start = 0usize;
    let mut row_w = 0.0_f32;
    for (i, w) in words.iter().enumerate() {
        let chip_w = estimate_chip_width(w, font_size, ui_scale);
        if i > row_start && row_w + gap + chip_w > limit {
            rows.push(row_start..i);
            row_start = i;
            row_w = chip_w;
        } else {
            row_w = if i == row_start {
                chip_w
            } else {
                row_w + gap + chip_w
            };
        }
    }
    rows.push(row_start..words.len());
    rows
}

/// Compute `(inner_card_width, available_content_height)` inside the `940×660`
/// Vocabulary modal, clamping to the actual window viewport when smaller.
fn modal_chip_metrics(window: &Window, th: &YeduTheme) -> (f32, f32) {
    let vp = window.viewport_size();
    let vp_w: f32 = vp.width.into();
    let vp_h: f32 = vp.height.into();
    let modal_w = (940.0 * th.ui_scale).min((vp_w - 48.0).max(520.0));
    let modal_h = (660.0 * th.ui_scale).min((vp_h - 48.0).max(420.0));
    // Rail (220*s) + content scroll padding (44) + card padding (36) + scrollbar gutter (16).
    let inner_card_w = (modal_w - 220.0 * th.ui_scale - 44.0 - 36.0 - 16.0).max(240.0);
    // Title bar (48*s) + content scroll padding (44).
    let avail_content_h = (modal_h - 48.0 * th.ui_scale - 44.0).max(280.0);
    (inner_card_w, avail_content_h)
}

fn matches_vocab_query(
    word: &str,
    query: &str,
    query_lower: &str,
    query_folded: Option<&str>,
) -> bool {
    if query.is_empty() {
        return true;
    }
    if word.contains(query) || word.to_lowercase().contains(query_lower) {
        return true;
    }
    if let Some(fq) = query_folded {
        anki::fold(word, true).contains(fq)
    } else {
        false
    }
}

/// The graded words of `lang` (not Chinese, which has several systems):
/// Korean NIKL levels, JLPT (level 1 = N5).
fn level_words(lang: Lang) -> Box<dyn Iterator<Item = (u8, &'static str)>> {
    match lang {
        Lang::Ko => Box::new(korean::curriculum_words()),
        Lang::Ja => Box::new(japanese::curriculum_words()),
        l if l.is_latin() => {
            if let Some(curr) = hanstat_reading_core::vocab::Curriculum::for_european(l) {
                Box::new(hanstat_reading_core::vocab::entries(curr).iter().copied())
            } else {
                Box::new(std::iter::empty())
            }
        }
        _ => Box::new(std::iter::empty()),
    }
}

fn level_list(lang: Lang) -> &'static [u8] {
    match lang {
        Lang::Ko => &korean::LEVELS,
        Lang::Ja => &japanese::LEVELS,
        l if l.is_latin() => &[1, 2, 3, 4, 5, 6],
        _ => &[],
    }
}

/// How many words `lang`'s list has at `level`.
fn level_count(lang: Lang, level: u8) -> usize {
    match lang {
        Lang::Ja => japanese::level_word_count(level),
        _ => level_words(lang).filter(|(l, _)| *l == level).count(),
    }
}

fn level_chip(lang: Lang, level: u8) -> String {
    match lang {
        Lang::Ja => format!("JLPT {}", japanese::level_name(level)),
        l if l.is_latin() => {
            format!("CEFR {}", hanstat_reading_core::vocab::cefr_name(level))
        }
        _ => format!("NIKL Level {level}"),
    }
}

pub fn render_vocab_modal(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let lang = app.vocab_lang;
    let pages: &[(VocabPage, &'static str, Icon)] = &[
        (VocabPage::Overview, "Known words", Icon::KnownWord),
        (VocabPage::Levels, "Vocabulary levels", Icon::Frequency),
        (VocabPage::Lists, "Imported lists", Icon::WordList),
        (VocabPage::Manual, "Manually marked", Icon::Selected),
        (VocabPage::Learned, "Learned from reading", Icon::Learned),
        (VocabPage::LookedUp, "Looked up", Icon::Find),
        (VocabPage::Saved, "Saved words", Icon::SaveWord),
        (VocabPage::Notes, "Notes & passages", Icon::Notes),
        (VocabPage::Names, "Names & terms", Icon::ProperName),
    ];

    let page_title = pages
        .iter()
        .find(|&&(p, _, _)| p == app.vocab_page)
        .map(|&(_, label, _)| label)
        .unwrap_or("Vocabulary");

    let lang_selector = div()
        .pb(px(10.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .id("vocab-lang-selector")
                .w_full()
                .h(th.sz(32.0))
                .px(th.sz(10.0))
                .rounded(px(8.0))
                .bg(th.surface0)
                .border_1()
                .border_color(if app.vocab_lang_menu_open {
                    th.mauve
                } else {
                    th.hairline
                })
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(th.hover_fill))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vocab_lang_menu_open = !this.vocab_lang_menu_open;
                    cx.notify();
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(th.sz(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .child(format!("{} · {}", lang.spec().native, lang.name())),
                )
                .child(icon(
                    if app.vocab_lang_menu_open {
                        Icon::Collapse
                    } else {
                        Icon::Expand
                    },
                    12.0,
                    false,
                    th.muted,
                )),
        )
        .when(app.vocab_lang_menu_open, |d| {
            let extra_langs = app.store.book_langs();
            let (primary_langs, other_langs) = app.store.settings.partition_languages(&extra_langs);
            let make_row = |l: Lang, cx: &mut Context<YeduApp>| {
                let is_sel = l == lang;
                menu_row(
                    gpui::SharedString::from(format!("voc-lang-{}", l.tag())),
                    format!("{} · {}", l.spec().native, l.name()),
                    if is_sel { Some(Icon::Confirm) } else { None },
                    None,
                    th,
                )
                .on_click(cx.listener(move |this, _, win, cx| {
                    this.vocab_lang = l;
                    this.notes.reset();
                    this.vocab_lang_menu_open = false;
                    this.vocab_clear_armed = false;
                    this.names_clear_armed = false;
                    this.add_word_input.update(cx, |inp, cx| inp.clear(win, cx));
                    cx.notify();
                }))
            };
            let mut pop = popover_surface(th)
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(primary_langs.into_iter().map(|l| make_row(l, cx)));
            if !other_langs.is_empty() {
                pop = pop
                    .child(
                        div()
                            .px(px(10.0))
                            .pt(px(6.0))
                            .pb(px(2.0))
                            .border_t_1()
                            .border_color(th.hairline)
                            .child(kicker("OTHER LANGUAGES", th.muted)),
                    )
                    .children(other_langs.into_iter().map(|l| make_row(l, cx)));
            }
            d.child(pop)
        });

    let mut rail = div()
        .id("vocab-rail-scroll")
        .w(th.sz(220.0))
        .flex_none()
        .h_full()
        .overflow_y_scroll()
        .rounded_l(px(crate::components::CARD_INNER_RADIUS))
        .bg(th.mantle)
        .border_r_1()
        .border_color(th.hairline)
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .px(px(10.0))
                .pb(px(8.0))
                .child(kicker("VOCABULARY", th.muted)),
        )
        .child(lang_selector);

    for &(page, label, ic) in pages {
        let active = app.vocab_page == page;
        let bg = if active {
            with_alpha(th.mauve, if th.dark { 0.18 } else { 0.13 })
        } else {
            with_alpha(th.mantle, 0.0)
        };
        let fg = if active { th.mauve_ink } else { th.subtext1 };
        let hover = th.hover_fill;
        rail = rail.child(
            div()
                .id(("vocab-nav", page as usize))
                .flex()
                .items_center()
                .gap(px(8.0))
                .overflow_hidden()
                .h(th.sz(32.0))
                .px(th.sz(10.0))
                .rounded(px(8.0))
                .bg(bg)
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !active { s.bg(hover) } else { s })
                .on_click(cx.listener(move |this, _, win, cx| {
                    this.vocab_page = page;
                    if page == VocabPage::Saved {
                        this.reload_saved_manager(cx);
                    }
                    this.notes.reset();
                    this.vocab_lang_menu_open = false;
                    this.vocab_clear_armed = false;
                    this.names_clear_armed = false;
                    this.add_word_input.update(cx, |inp, cx| inp.clear(win, cx));
                    cx.notify();
                }))
                .child(icon(ic, 14.5, active, fg))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(th.sz(13.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(fg)
                        .child(label),
                ),
        );
    }

    rail = rail.child(
        div()
            .id("vocab-progress")
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(th.sz(32.0))
            .px(th.sz(10.0))
            .rounded(px(8.0))
            .cursor_pointer()
            .hover({
                let hover = th.hover_fill;
                move |s| s.bg(hover)
            })
            .text_size(th.sz(13.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(th.mauve_ink)
            .child(icon(Icon::WordHistory, 14.5, false, th.mauve_ink))
            .child("History")
            .on_click(cx.listener(move |app, _, win, cx| {
                app.close_active_modal(Some(win), cx);
                crate::views::progress::vocabulary::open(app, lang, None, cx);
            })),
    );
    let content: Div = match app.vocab_page {
        VocabPage::Overview => render_overview(app, lang, th, window, cx),
        VocabPage::Levels => render_levels(app, lang, th, cx),
        VocabPage::Lists => render_lists(app, lang, th, cx),
        VocabPage::Manual => render_manual(app, lang, th, window, cx),
        VocabPage::Learned => render_learned(app, lang, th, window, cx),
        VocabPage::LookedUp => render_looked_up(app, lang, th, window, cx),
        VocabPage::Notes => crate::views::notes::render(app, lang, th, window, cx),
        VocabPage::Names => render_names(app, lang, th, window, cx),
        VocabPage::Saved => {
            let page = render_saved(app, lang, th, window, cx);
            minding(page, cx)
        }
    };

    let lang_badge = pill_badge(
        lang.name(),
        match lang {
            Lang::Zh => th.mauve,
            Lang::Ko => th.teal,
            Lang::Ja => th.peach,
            Lang::En => th.blue,
            Lang::De => th.yellow,
            Lang::Fr => th.green,
            Lang::Es => th.red,
            Lang::Id => th.peach,
        },
        match lang {
            Lang::Zh => th.mauve_ink,
            Lang::Ko => th.teal_ink,
            Lang::Ja => th.peach_ink,
            Lang::En => th.blue_ink,
            Lang::De => th.yellow_ink,
            Lang::Fr => th.green_ink,
            Lang::Es => th.red_ink,
            Lang::Id => th.peach_ink,
        },
        th.dark,
    )
    .into_any_element();

    crate::components::modal_frame_with_rail(
        940.0,
        660.0,
        rail.into_any_element(),
        page_title,
        Some(lang_badge),
        icon_button("vocab-close-x", Icon::Close, false, None, th)
            .on_click(cx.listener(|this, _, win, cx| {
                this.close_active_modal(Some(win), cx);
            }))
            .into_any_element(),
        div()
            .id("vocab-content-scroll")
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(22.0))
            .child(content.w_full().min_w_0())
            .into_any_element(),
        th,
    )
}

fn render_overview(
    app: &YeduApp,
    lang: Lang,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let ko = !lang.is_zh();
    let (level_words, list_words, marked_words, read_books): (
        usize,
        usize,
        usize,
        Vec<&known::ReadBook>,
    ) = if ko {
        let lvl = level_words(lang)
            .filter(|(l, _)| app.store.known.lang_words_or_empty(lang).levels.contains(l))
            .count();
        let lst: usize = app
            .store
            .known
            .lang_words_or_empty(lang)
            .lists
            .iter()
            .map(|l| l.words.len())
            .sum();
        let mrk = app.store.known.lang_words_or_empty(lang).marked.len();
        let rbs = app
            .store
            .known
            .read
            .iter()
            .filter(|r| r.lang() == lang)
            .collect();
        (lvl, lst, mrk, rbs)
    } else {
        let mut lvl = 0usize;
        for &b in &app.store.known.levels {
            lvl += known::hsk_count(b);
        }
        for &b in &app.store.known.hsk2021 {
            lvl += known::hsk2021_count(b);
        }
        for &b in &app.store.known.hsk2 {
            lvl += known::hsk2_count(b);
        }
        for &b in &app.store.known.tocfl {
            lvl += known::tocfl_count(b);
        }
        let lst: usize = app
            .store
            .known
            .lists
            .iter()
            .filter(|l| l.enabled)
            .map(|l| l.words.len())
            .sum();
        let mrk = app.store.known.marked.len();
        let rbs = app
            .store
            .known
            .read
            .iter()
            .filter(|r| r.lang().is_zh())
            .collect();
        (lvl, lst, mrk, rbs)
    };
    let read_words: usize = app
        .store
        .known
        .learned_reading_words(lang, app.fold_trad_simp, false)
        .len();
    let combined = if let Some(k) = app.reader_knowledge[lang].as_ref() {
        k.words.values().filter(|s| s.is_known()).count()
    } else if ko {
        app.store
            .known
            .known_words_for_export(lang, false, &[])
            .len()
    } else {
        app.store.known_words_total
    };
    let (anki_s, _) = cached_anki_settings_and_profiles();
    let anki_label = if anki_s.enabled { "Connected" } else { "Off" };

    let mut tiles = div().flex().flex_wrap().gap(px(10.0));
    for (idx, (lbl, val, accent, target_page)) in [
        (
            "Vocabulary levels",
            fmt_int(level_words as u64),
            th.blue_ink,
            VocabPage::Levels,
        ),
        (
            "Imported lists",
            fmt_int(list_words as u64),
            th.teal_ink,
            VocabPage::Lists,
        ),
        (
            "Manually marked",
            fmt_int(marked_words as u64),
            th.mauve_ink,
            VocabPage::Manual,
        ),
        (
            "Books marked read",
            format!(
                "{} ({} books)",
                fmt_int(read_words as u64),
                read_books.len()
            ),
            th.green_ink,
            VocabPage::Learned,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        tiles = tiles.child(
            div()
                .id(("voc-ov-tile", idx))
                .flex_1()
                .min_w(th.sz(145.0))
                .p(px(12.0))
                .rounded(px(9.0))
                .bg(th.mantle)
                .border_1()
                .border_color(th.hairline)
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(th.hover_fill))
                .on_click(cx.listener(move |this, _, win, cx| {
                    this.vocab_page = target_page;
                    this.add_word_input.update(cx, |inp, cx| inp.clear(win, cx));
                    cx.notify();
                }))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(div().text_size(th.sz(11.5)).text_color(th.muted).child(lbl))
                .child(
                    div()
                        .text_size(th.sz(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent)
                        .child(val),
                ),
        );
    }

    // Read-only Anki summary tile linking directly to Settings → Anki
    tiles = tiles.child(
        div()
            .id("voc-ov-anki-tile")
            .flex_1()
            .min_w(th.sz(145.0))
            .p(px(12.0))
            .rounded(px(9.0))
            .bg(th.mantle)
            .border_1()
            .border_color(th.hairline)
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(th.hover_fill))
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_settings(SettingsPage::Anki, cx);
            }))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(th.sz(11.5))
                            .text_color(th.muted)
                            .child("Anki"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .text_size(th.sz(11.0))
                            .text_color(th.blue_ink)
                            .child("Settings")
                            .child(icon(Icon::Next, 12.0, false, th.blue_ink)),
                    ),
            )
            .child(
                div()
                    .text_size(th.sz(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if anki_s.enabled {
                        th.green_ink
                    } else {
                        th.muted
                    })
                    .child(anki_label),
            ),
    );

    let mut col = div().flex().flex_col().gap(px(16.0)).child(
        card(th)
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(kicker(
                        format!(
                            "COMBINED {} KNOWN VOCABULARY",
                            lang.spec().name.to_uppercase()
                        ),
                        th.muted,
                    ))
                    .when(combined > 0, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    button(
                                        "voc-ov-export-csv",
                                        "Export .csv",
                                        Some(Icon::Export),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.export_all_known_words_dialog(lang, true, cx);
                                        },
                                    )),
                                )
                                .child(
                                    button(
                                        "voc-ov-export-txt",
                                        "Export .txt",
                                        Some(Icon::Export),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.export_all_known_words_dialog(lang, false, cx);
                                        },
                                    )),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .text_size(th.sz(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.mauve_ink)
                    .child(format!("{} words", fmt_int(combined as u64))),
            )
            .child(tiles),
    );

    if lang.is_zh() {
        col = col.child(
            card(th)
                .p(px(16.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(th.sz(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .child("Match Traditional ↔ Simplified"),
                        )
                        .child(
                            div()
                                .text_size(th.sz(12.0))
                                .text_color(th.muted)
                                .child("Fold Traditional and Simplified Chinese variants when matching books against Anki, HSK/TOCFL levels, word lists, and books marked read."),
                        ),
                )
                .child(
                    toggle_switch("vocab-fold-ts", app.fold_trad_simp, th).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.fold_trad_simp = !this.fold_trad_simp;
                            let (mut anki_s, _) = anki::Settings::load();
                            anki_s.match_across_scripts = this.fold_trad_simp;
                            let _ = anki_s.save();
                            invalidate_anki_view_cache();
                            this.trigger_read_rule_reconcile(false, 0, true, cx);
                            this.push_toast(
                                if this.fold_trad_simp {
                                    "Enabled Traditional ↔ Simplified matching"
                                } else {
                                    "Disabled Traditional ↔ Simplified matching"
                                },
                                cx,
                            );
                        },
                    )),
                ),
        );
    }

    if !lang.is_zh() {
        col = col.child(
            card(th)
                .p(px(16.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(th.sz(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .child(crate::reader_state::WORD_FORMS_LABEL),
                        )
                        .child(
                            div()
                                .text_size(th.sz(12.0))
                                .text_color(th.muted)
                                .child(crate::reader_state::WORD_FORMS_HELP),
                        ),
                )
                .child(
                    toggle_switch("vocab-word-forms", app.store.known.match_word_forms, th)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_match_word_forms(!this.store.known.match_word_forms, cx);
                        })),
                ),
        );
    }

    // Unified searchable "All Known Words" browser across all sources with 1-tap unmark.
    let all_q = app.vocab_all_search_input.read(cx).value.trim().to_owned();
    let all_ql = all_q.to_lowercase();
    let all_qf =
        (lang.is_zh() && app.fold_trad_simp && !all_q.is_empty()).then(|| anki::fold(&all_q, true));
    let mut all_rows: Vec<(String, &'static str, bool)> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut push_all = |w: &str, src: &'static str, removable: bool| {
        let t = w.trim();
        if t.is_empty() {
            return;
        }
        let key = if lang.is_zh() && app.fold_trad_simp {
            anki::fold(t, true)
        } else {
            t.to_owned()
        };
        if !seen.insert(key) {
            return;
        }
        if matches_vocab_query(t, &all_q, &all_ql, all_qf.as_deref())
            || src.to_lowercase().contains(&all_ql)
        {
            all_rows.push((t.to_owned(), src, removable));
        }
    };
    if let Some(k) = app.reader_knowledge[lang].as_ref() {
        for (w, st) in &k.words {
            if matches!(st, anki::Status::Mature | anki::Status::Young) {
                push_all(w, "Anki", false);
            }
        }
    }
    if ko {
        let lw = app.store.known.lang_words_or_empty(lang);
        for w in &lw.marked {
            push_all(w, "Manual", true);
        }
        for l in lw.lists.iter().filter(|l| l.enabled) {
            for w in &l.words {
                push_all(w, "List", true);
            }
        }
        for w in app.store.known.learned_reading_words(lang, false, false) {
            push_all(&w, "Reading", true);
        }
        for (lvl, w) in self::level_words(lang) {
            if lw.levels.contains(&lvl) {
                push_all(w, "Level", true);
            }
        }
    } else {
        for w in &app.store.known.marked {
            push_all(w, "Manual", true);
        }
        for l in app.store.known.lists.iter().filter(|l| l.enabled) {
            for w in &l.words {
                push_all(w, "List", true);
            }
        }
        for w in app
            .store
            .known
            .learned_reading_words(Lang::Zh, app.fold_trad_simp, false)
        {
            push_all(&w, "Reading", true);
        }
        for (src, w) in app.store.known.sourced_words(app.fold_trad_simp) {
            if matches!(src, known::WordSource::Levels) {
                push_all(w, "Level", true);
            }
        }
    }
    all_rows.sort_by(|a, b| a.0.cmp(&b.0));
    let shown_n = all_rows.len();
    let row_arc = std::sync::Arc::new(all_rows);
    let th_c = *th;
    let ent_c = cx.entity().clone();
    let row_h = (36.0 * th.ui_scale).round();
    let list_h = ((shown_n as f32) * row_h).min(280.0 * th.ui_scale);
    let all_browser_body: gpui::AnyElement =
        if shown_n == 0 {
            div()
                .py(px(6.0))
                .text_size(th.sz(12.5))
                .text_color(th.muted)
                .child(if all_q.is_empty() {
                    "No known words yet for this language."
                } else {
                    "No known words match your search."
                })
                .into_any_element()
        } else {
            bind_nested_uniform_list_scroll(
                gpui::uniform_list("vocab-all-known-list", shown_n, move |range, _win, _cx| {
                    let mut out = Vec::with_capacity(range.len());
                    for i in range {
                        let Some((word, src, removable)) = row_arc.get(i) else {
                            continue;
                        };
                        let w_rm = word.clone();
                        let ent_rm = ent_c.clone();
                        out.push(
                            div()
                                .w_full()
                                .pb(px(4.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded(px(6.0))
                                        .bg(th_c.mantle)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .text_size(th_c.sz(13.0))
                                                        .text_color(th_c.text)
                                                        .truncate()
                                                        .child(word.clone()),
                                                )
                                                .child(pill_badge(
                                                    *src,
                                                    th_c.surface1,
                                                    th_c.subtext1,
                                                    th_c.dark,
                                                )),
                                        )
                                        .when(*removable, |d| {
                                            d.child(
                                                button(
                                                    ("all-unmark", i),
                                                    "Unmark",
                                                    None,
                                                    ButtonVariant::Ghost,
                                                    false,
                                                    &th_c,
                                                )
                                                .h(th_c.sz(22.0))
                                                .px(px(7.0))
                                                .text_size(th_c.sz(11.0))
                                                .on_click(move |_, _, cx| {
                                                    ent_rm.update(cx, |this, cx| {
                                                        this.mark_word_unknown(&w_rm, lang, cx);
                                                    });
                                                }),
                                            )
                                        }),
                                )
                                .into_any_element(),
                        );
                    }
                    out
                })
                .h(px(list_h.max(row_h)))
                .w_full(),
                app.vocab_all_scroll.clone(),
            )
            .into_any_element()
        };

    col = col.child(
        card(th)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(kicker(
                format!("ALL KNOWN WORDS ({})", fmt_int(shown_n as u64)),
                th.muted,
            ))
            .child(text_input(&app.vocab_all_search_input, th, window, cx))
            .child(all_browser_body),
    );

    col
}

type AnkiViewCacheEntry = (
    std::time::Instant,
    anki::Settings,
    std::sync::Arc<Vec<anki::Profile>>,
);
static ANKI_VIEW_CACHE: std::sync::Mutex<Option<AnkiViewCacheEntry>> = std::sync::Mutex::new(None);
static USER_DICT_CACHE: std::sync::Mutex<Option<(std::time::Instant, Vec<String>)>> =
    std::sync::Mutex::new(None);

pub fn invalidate_anki_view_cache() {
    if let Ok(mut g) = ANKI_VIEW_CACHE.lock() {
        *g = None;
    }
}

pub fn invalidate_user_dict_cache() {
    if let Ok(mut g) = USER_DICT_CACHE.lock() {
        *g = None;
    }
}

pub fn cached_anki_settings_and_profiles() -> (anki::Settings, std::sync::Arc<Vec<anki::Profile>>) {
    if let Ok(g) = ANKI_VIEW_CACHE.lock()
        && let Some((ts, s, p)) = g.as_ref()
        && ts.elapsed() < std::time::Duration::from_secs(15)
    {
        return (s.clone(), std::sync::Arc::clone(p));
    }
    let (s, _) = anki::Settings::load();
    let p = std::sync::Arc::new(anki::find_profiles());
    if let Ok(mut g) = ANKI_VIEW_CACHE.lock() {
        *g = Some((
            std::time::Instant::now(),
            s.clone(),
            std::sync::Arc::clone(&p),
        ));
    }
    (s, p)
}

fn cached_user_dict_words() -> Vec<String> {
    if let Ok(g) = USER_DICT_CACHE.lock()
        && let Some((ts, words)) = g.as_ref()
        && ts.elapsed() < std::time::Duration::from_secs(10)
    {
        return words.clone();
    }
    let words = hanstat::load_user_dict().0;
    if let Ok(mut g) = USER_DICT_CACHE.lock() {
        *g = Some((std::time::Instant::now(), words.clone()));
    }
    words
}

fn render_levels(app: &YeduApp, lang: Lang, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let ko = !lang.is_zh();
    if ko {
        let mut chips = div().flex().flex_wrap().gap(px(8.0));
        for &lvl in level_list(lang) {
            let on = app
                .store
                .known
                .lang_words_or_empty(lang)
                .levels
                .contains(&lvl);
            let count = level_count(lang, lvl);
            chips = chips.child(
                button(
                    ("ko-lvl", lvl as usize),
                    format!("{} ({})", level_chip(lang, lvl), fmt_int(count as u64)),
                    None,
                    if on {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(30.0))
                .px(px(12.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let v = &mut this
                        .store
                        .known
                        .lang_words_mut(lang)
                        .expect("not Chinese")
                        .levels;
                    if let Some(pos) = v.iter().position(|&x| x == lvl) {
                        v.remove(pos);
                    } else {
                        v.push(lvl);
                        v.sort_unstable();
                    }
                    let _ = this.store.known.save();
                    this.trigger_library_recompute(cx);
                })),
            );
        }
        let mut quick = div().flex().flex_wrap().gap(px(6.0));
        for &up_to in level_list(lang) {
            quick = quick.child(
                button(
                    ("ko-upto", up_to as usize),
                    if lang.is_ja() {
                        format!("Up to {}", japanese::level_name(up_to))
                    } else {
                        format!("Up to {up_to}")
                    },
                    None,
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .h(th.sz(24.0))
                .px(px(8.0))
                .text_size(th.sz(11.5))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store
                        .known
                        .lang_words_mut(lang)
                        .expect("not Chinese")
                        .levels = (1..=up_to).collect();
                    let _ = this.store.known.save();
                    this.trigger_library_recompute(cx);
                })),
            );
        }
        quick = quick
            .child(
                button(
                    "ko-lvl-all",
                    "Select all",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(24.0))
                .px(px(8.0))
                .text_size(th.sz(11.5))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store
                        .known
                        .lang_words_mut(lang)
                        .expect("not Chinese")
                        .levels = level_list(lang).to_vec();
                    let _ = this.store.known.save();
                    this.trigger_library_recompute(cx);
                })),
            )
            .child(
                button(
                    "ko-lvl-clear",
                    "Clear all",
                    None,
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .h(th.sz(24.0))
                .px(px(8.0))
                .text_size(th.sz(11.5))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store
                        .known
                        .lang_words_mut(lang)
                        .expect("not Chinese")
                        .levels
                        .clear();
                    let _ = this.store.known.save();
                    this.trigger_library_recompute(cx);
                })),
            );
        return div().flex().flex_col().gap(px(16.0)).child(
            card(th)
                .p(px(18.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker(
                    if lang.is_ja() {
                        "JLPT N5–N1 (UNOFFICIAL LISTS, JONATHAN WALLER)"
                    } else if lang.is_latin() {
                        "CEFR A1–C2 BANDS (≈ BY FREQUENCY, CC BY-SA 4.0)"
                    } else {
                        "KOREAN NIKL CURRICULUM LEVELS 1–6"
                    },
                    th.subtext1,
                ))
                .child(chips)
                .child(quick),
        );
    }

    // Chinese: HSK 3.0 (2025), HSK 3.0 (2021), HSK 2.0 (2012), TOCFL (2024)
    let mut hsk30 = div().flex().flex_wrap().gap(px(8.0));
    for &b in &known::BANDS {
        let on = app.store.known.levels.contains(&b);
        let lbl = if b == 7 {
            format!("HSK 7–9 ({})", fmt_int(known::hsk_count(b) as u64))
        } else {
            format!("HSK {b} ({})", fmt_int(known::hsk_count(b) as u64))
        };
        hsk30 = hsk30.child(
            button(
                ("lvl-hsk30", b as usize),
                lbl,
                None,
                if on {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                false,
                th,
            )
            .h(th.sz(30.0))
            .px(px(12.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                let v = &mut this.store.known.levels;
                if let Some(pos) = v.iter().position(|&x| x == b) {
                    v.remove(pos);
                } else {
                    v.push(b);
                    v.sort_unstable();
                }
                let _ = this.store.known.save();
                this.trigger_library_recompute(cx);
            })),
        );
    }
    let mut hsk30_upto = div().flex().flex_wrap().gap(px(5.0));
    for &b in &known::BANDS {
        hsk30_upto = hsk30_upto.child(
            button(
                ("hsk30-upto", b as usize),
                if b == 7 {
                    "All 1–9".to_owned()
                } else {
                    format!("1–{b}")
                },
                None,
                ButtonVariant::Ghost,
                false,
                th,
            )
            .h(th.sz(24.0))
            .px(px(8.0))
            .text_size(th.sz(11.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.store.known.levels = (1..=b).collect();
                let _ = this.store.known.save();
                this.trigger_library_recompute(cx);
            })),
        );
    }

    let mut hsk2021 = div().flex().flex_wrap().gap(px(8.0));
    for &b in &known::BANDS {
        let on = app.store.known.hsk2021.contains(&b);
        let lbl = if b == 7 {
            format!("7–9 ({})", fmt_int(known::hsk2021_count(b) as u64))
        } else {
            format!("Band {b} ({})", fmt_int(known::hsk2021_count(b) as u64))
        };
        hsk2021 = hsk2021.child(
            button(
                ("lvl-hsk2021", b as usize),
                lbl,
                None,
                if on {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                false,
                th,
            )
            .h(th.sz(28.0))
            .px(px(10.0))
            .text_size(th.sz(12.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                let v = &mut this.store.known.hsk2021;
                if let Some(pos) = v.iter().position(|&x| x == b) {
                    v.remove(pos);
                } else {
                    v.push(b);
                    v.sort_unstable();
                }
                let _ = this.store.known.save();
                this.trigger_library_recompute(cx);
            })),
        );
    }

    let mut hsk20 = div().flex().flex_wrap().gap(px(8.0));
    for &b in &known::HSK2_LEVELS {
        let on = app.store.known.hsk2.contains(&b);
        hsk20 = hsk20.child(
            button(
                ("lvl-hsk20", b as usize),
                format!("HSK 2.0 · {b} ({})", fmt_int(known::hsk2_count(b) as u64)),
                None,
                if on {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                false,
                th,
            )
            .h(th.sz(28.0))
            .px(px(10.0))
            .text_size(th.sz(12.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                let v = &mut this.store.known.hsk2;
                if let Some(pos) = v.iter().position(|&x| x == b) {
                    v.remove(pos);
                } else {
                    v.push(b);
                    v.sort_unstable();
                }
                let _ = this.store.known.save();
                this.trigger_library_recompute(cx);
            })),
        );
    }

    let mut tocfl = div().flex().flex_wrap().gap(px(8.0));
    for &lvl in &known::TOCFL_LEVELS {
        let on = app.store.known.tocfl.contains(&lvl);
        tocfl = tocfl.child(
            button(
                ("lvl-tocfl", lvl as usize),
                format!(
                    "{} ({})",
                    known::tocfl_level_name(lvl),
                    fmt_int(known::tocfl_count(lvl) as u64)
                ),
                None,
                if on {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                false,
                th,
            )
            .h(th.sz(28.0))
            .px(px(10.0))
            .text_size(th.sz(12.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                let v = &mut this.store.known.tocfl;
                if let Some(pos) = v.iter().position(|&x| x == lvl) {
                    v.remove(pos);
                } else {
                    v.push(lvl);
                    v.sort_unstable();
                }
                let _ = this.store.known.save();
                this.trigger_library_recompute(cx);
            })),
        );
    }

    let active_curr = app.vocab_zh_curriculum;
    let tab_bar = segmented_track(th)
        .w_full()
        .child(
            segmented_item(
                "zh-curr-2025",
                if app.store.known.levels.is_empty() {
                    "HSK 3.0 (2025)".to_owned()
                } else {
                    format!("HSK 3.0 (2025) · {}", app.store.known.levels.len())
                },
                active_curr == ZhCurriculum::Hsk3_2025,
                th,
            )
            .flex_1()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.vocab_zh_curriculum = ZhCurriculum::Hsk3_2025;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "zh-curr-2021",
                if app.store.known.hsk2021.is_empty() {
                    "HSK 3.0 (2021)".to_owned()
                } else {
                    format!("HSK 3.0 (2021) · {}", app.store.known.hsk2021.len())
                },
                active_curr == ZhCurriculum::Hsk3_2021,
                th,
            )
            .flex_1()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.vocab_zh_curriculum = ZhCurriculum::Hsk3_2021;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "zh-curr-hsk2",
                if app.store.known.hsk2.is_empty() {
                    "HSK 2.0".to_owned()
                } else {
                    format!("HSK 2.0 · {}", app.store.known.hsk2.len())
                },
                active_curr == ZhCurriculum::Hsk2,
                th,
            )
            .flex_1()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.vocab_zh_curriculum = ZhCurriculum::Hsk2;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "zh-curr-tocfl",
                if app.store.known.tocfl.is_empty() {
                    "TOCFL".to_owned()
                } else {
                    format!("TOCFL · {}", app.store.known.tocfl.len())
                },
                active_curr == ZhCurriculum::Tocfl,
                th,
            )
            .flex_1()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.vocab_zh_curriculum = ZhCurriculum::Tocfl;
                cx.notify();
            })),
        );

    let zh_quick_row = |prefix: &'static str, bands: &'static [u8], curr: ZhCurriculum| {
        let mut r = div().flex().flex_wrap().gap(px(5.0));
        for &b in bands {
            r = r.child(
                button(
                    (prefix, b as usize),
                    format!("Up to {b}"),
                    None,
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .h(th.sz(24.0))
                .px(px(8.0))
                .text_size(th.sz(11.5))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let target: Vec<u8> = bands.iter().copied().filter(|&x| x <= b).collect();
                    match curr {
                        ZhCurriculum::Hsk3_2025 => this.store.known.levels = target,
                        ZhCurriculum::Hsk3_2021 => this.store.known.hsk2021 = target,
                        ZhCurriculum::Hsk2 => this.store.known.hsk2 = target,
                        ZhCurriculum::Tocfl => this.store.known.tocfl = target,
                    }
                    let _ = this.store.known.save();
                    this.trigger_library_recompute(cx);
                })),
            );
        }
        r.child(
            button(
                (prefix, 98usize),
                "Select all",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .h(th.sz(24.0))
            .px(px(8.0))
            .text_size(th.sz(11.5))
            .on_click(cx.listener(move |this, _, _, cx| {
                let target = bands.to_vec();
                match curr {
                    ZhCurriculum::Hsk3_2025 => this.store.known.levels = target,
                    ZhCurriculum::Hsk3_2021 => this.store.known.hsk2021 = target,
                    ZhCurriculum::Hsk2 => this.store.known.hsk2 = target,
                    ZhCurriculum::Tocfl => this.store.known.tocfl = target,
                }
                let _ = this.store.known.save();
                this.trigger_library_recompute(cx);
            })),
        )
        .child(
            button(
                (prefix, 99usize),
                "Clear all",
                None,
                ButtonVariant::Ghost,
                false,
                th,
            )
            .h(th.sz(24.0))
            .px(px(8.0))
            .text_size(th.sz(11.5))
            .on_click(cx.listener(move |this, _, _, cx| {
                match curr {
                    ZhCurriculum::Hsk3_2025 => this.store.known.levels.clear(),
                    ZhCurriculum::Hsk3_2021 => this.store.known.hsk2021.clear(),
                    ZhCurriculum::Hsk2 => this.store.known.hsk2.clear(),
                    ZhCurriculum::Tocfl => this.store.known.tocfl.clear(),
                }
                let _ = this.store.known.save();
                this.trigger_library_recompute(cx);
            })),
        )
    };

    let active_card = match active_curr {
        ZhCurriculum::Hsk3_2025 => card(th)
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(kicker("HSK 3.0 (2025 SYLLABUS)", th.subtext1))
            .child(hsk30)
            .child(hsk30_upto)
            .child(zh_quick_row(
                "zh-all-25",
                &known::BANDS,
                ZhCurriculum::Hsk3_2025,
            )),
        ZhCurriculum::Hsk3_2021 => card(th)
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(kicker("HSK 3.0 (2021 STANDARD)", th.subtext1))
            .child(hsk2021)
            .child(zh_quick_row(
                "zh-all-21",
                &known::BANDS,
                ZhCurriculum::Hsk3_2021,
            )),
        ZhCurriculum::Hsk2 => card(th)
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(kicker("HSK 2.0 (2012)", th.subtext1))
            .child(hsk20)
            .child(zh_quick_row(
                "zh-all-h2",
                &known::HSK2_LEVELS,
                ZhCurriculum::Hsk2,
            )),
        ZhCurriculum::Tocfl => card(th)
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(kicker("TOCFL (2024 TRADITIONAL)", th.subtext1))
            .child(tocfl)
            .child(zh_quick_row(
                "zh-all-tc",
                &known::TOCFL_LEVELS,
                ZhCurriculum::Tocfl,
            )),
    };

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(tab_bar)
        .child(active_card)
}

fn render_lists(app: &YeduApp, lang: Lang, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let ko = !lang.is_zh();
    let lists = if ko {
        &app.store.known.lang_words_or_empty(lang).lists
    } else {
        &app.store.known.lists
    };
    let mut c = card(th).p(px(18.0)).flex().flex_col().gap(px(10.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(kicker(
                format!("IMPORTED WORD LISTS ({})", lists.len()),
                th.muted,
            ))
            .child(
                button(
                    "btn-import-wordlist",
                    "Import list(s)…",
                    Some(Icon::Import),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .text_size(th.sz(12.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.import_word_list_dialog(cx);
                })),
            ),
    );
    if lists.is_empty() {
        c = c.child(
            div()
                .text_size(th.sz(13.0))
                .text_color(th.subtext1)
                .child("No word lists imported yet. Import one or more TXT/CSV files."),
        );
    } else {
        for (i, list) in lists.iter().enumerate() {
            let path_rm = list.path.clone();
            let path_tog = list.path.clone();
            let name_rm = list.name.clone();
            let list_enabled = list.enabled;
            c = c.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(th.mantle)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(toggle_switch(("tog-wlist", i), list_enabled, th).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if ko {
                                        if let Some(l) = this
                                            .store
                                            .known
                                            .lang_words_mut(lang)
                                            .expect("not Chinese")
                                            .lists
                                            .iter_mut()
                                            .find(|l| l.path == path_tog)
                                        {
                                            l.enabled = !l.enabled;
                                        }
                                    } else if let Some(l) = this
                                        .store
                                        .known
                                        .lists
                                        .iter_mut()
                                        .find(|l| l.path == path_tog)
                                    {
                                        l.enabled = !l.enabled;
                                    }
                                    let _ = this.store.known.save();
                                    this.trigger_library_recompute(cx);
                                }),
                            ))
                            .child(
                                div()
                                    .text_size(th.sz(13.0))
                                    .text_color(if list_enabled { th.text } else { th.muted })
                                    .child(list.name.clone()),
                            )
                            .child(div().text_size(th.sz(12.0)).text_color(th.muted).child(
                                format!(
                                    "{} words{}",
                                    fmt_int(list.words.len() as u64),
                                    if list_enabled { "" } else { " (disabled)" }
                                ),
                            )),
                    )
                    .child(
                        button(
                            ("rm-wlist", i),
                            "Remove",
                            Some(Icon::Close),
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(24.0))
                        .px(px(8.0))
                        .text_size(th.sz(11.5))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if ko {
                                this.store
                                    .known
                                    .lang_words_mut(lang)
                                    .expect("not Chinese")
                                    .lists
                                    .retain(|l| l.path != path_rm);
                            } else {
                                this.store.known.lists.retain(|l| l.path != path_rm);
                            }
                            let _ = this.store.known.save();
                            this.trigger_library_recompute(cx);
                            this.push_toast(format!("Removed word list “{name_rm}”"), cx);
                        })),
                    ),
            );
        }
    }
    div().flex().flex_col().child(c)
}

#[derive(Clone, Copy)]
enum ChipRemoveAction {
    ManualKnown(Lang),
    ManualUnknown(Lang),
    LearnedExclude(Lang),
    Name(Lang),
}

#[derive(Clone, Copy)]
struct ChipListStyle {
    bg: gpui::Hsla,
    border: gpui::Hsla,
    text: gpui::Hsla,
    icon: gpui::Hsla,
    font_base: f32,
}

fn apply_chip_remove(
    this: &mut YeduApp,
    action: ChipRemoveAction,
    word: &str,
    cx: &mut Context<YeduApp>,
) {
    match action {
        ChipRemoveAction::ManualKnown(lang) => {
            if !lang.is_zh() {
                this.store
                    .known
                    .lang_words_mut(lang)
                    .expect("not Chinese")
                    .marked
                    .retain(|x| x != word);
            } else {
                this.store.known.marked.retain(|x| x != word);
            }
            let _ = this.store.known.save();
            this.trigger_library_recompute(cx);
        }
        ChipRemoveAction::ManualUnknown(lang) => {
            if !lang.is_zh() {
                this.store
                    .known
                    .lang_words_mut(lang)
                    .expect("not Chinese")
                    .unknown
                    .retain(|x| x != word);
            } else {
                this.store.known.unknown.retain(|x| x != word);
            }
            let _ = this.store.known.save();
            this.trigger_library_recompute(cx);
        }
        ChipRemoveAction::LearnedExclude(lang) => {
            let target = if !lang.is_zh() {
                &mut this
                    .store
                    .known
                    .lang_words_mut(lang)
                    .expect("not Chinese")
                    .taken_back
            } else {
                &mut this.store.known.taken_back
            };
            if !target.iter().any(|x| x == word) {
                target.push(word.to_owned());
            }
            let _ = this.store.known.save();
            this.trigger_library_recompute(cx);
        }
        ChipRemoveAction::Name(lang) => {
            if !lang.is_zh() {
                this.store
                    .known
                    .lang_words_mut(lang)
                    .expect("not Chinese")
                    .names
                    .retain(|x| x != word);
                let _ = this.store.known.save();
            } else {
                let (mut cur, _) = hanstat::load_user_dict();
                cur.retain(|x| x != word);
                let _ = hanstat::save_user_dict(&cur);
                invalidate_user_dict_cache();
                this.user_names.remove(word);
            }
            this.auto_refresh_done_key = None;
            crate::reader_state::invalidate_word_mark_cache();
            this.trigger_library_recompute(cx);
            this.push_toast(format!("Removed “{word}” from Names & terms"), cx);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_packed_chip_list(
    app: &YeduApp,
    list_id: &'static str,
    chip_prefix: &'static str,
    del_prefix: &'static str,
    words: Vec<String>,
    inner_card_w: f32,
    max_list_h: f32,
    style: ChipListStyle,
    action: ChipRemoveAction,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> gpui::AnyElement {
    let gap = 6.0_f32;
    let font_px = style.font_base * th.ui_scale;
    let chip_row_h = (34.0 * th.ui_scale).round();

    if words.len() > 25 {
        let rows = std::sync::Arc::new(pack_chip_rows(
            &words,
            inner_card_w,
            font_px,
            gap,
            th.ui_scale,
        ));
        let row_count = rows.len();
        let list_h = ((row_count as f32) * chip_row_h).min(max_list_h);
        let words_arc = std::sync::Arc::new(words);
        let th_c = *th;
        let ent = cx.entity().clone();
        bind_nested_uniform_list_scroll(
            gpui::uniform_list(list_id, row_count, move |range, _win, _cx| {
                let mut out = Vec::with_capacity(range.len());
                for r in range {
                    let Some(row_range) = rows.get(r).cloned() else {
                        continue;
                    };
                    let mut row_el = div()
                        .w_full()
                        .h(px(chip_row_h))
                        .overflow_hidden()
                        .pb(px(gap))
                        .flex()
                        .items_center()
                        .gap(px(gap));
                    for i in row_range {
                        let w = &words_arc[i];
                        let w_del = w.clone();
                        let ent_c = ent.clone();
                        row_el = row_el.child(
                            div()
                                .id((chip_prefix, i))
                                .max_w_full()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(9.0))
                                .py(px(3.5))
                                .rounded(px(7.0))
                                .bg(style.bg)
                                .border_1()
                                .border_color(style.border)
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(th_c.sz(style.font_base))
                                        .text_color(style.text)
                                        .child(w.clone()),
                                )
                                .child(
                                    div()
                                        .id((del_prefix, i))
                                        .flex_none()
                                        .cursor(CursorStyle::PointingHand)
                                        .on_click(move |_, _, cx| {
                                            ent_c.update(cx, |this, cx| {
                                                apply_chip_remove(this, action, &w_del, cx);
                                            });
                                        })
                                        .child(icon(Icon::Close, 11.0, false, style.icon)),
                                ),
                        );
                    }
                    out.push(row_el.into_any_element());
                }
                out
            })
            .w_full()
            .h(px(list_h)),
            app.nested_list_scroll(list_id),
        )
        .into_any_element()
    } else {
        let mut chips = div().flex().flex_wrap().gap(px(gap));
        for (i, w) in words.iter().enumerate() {
            let w_del = w.clone();
            chips = chips.child(
                div()
                    .id((chip_prefix, i))
                    .max_w_full()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(9.0))
                    .py(px(3.5))
                    .rounded(px(7.0))
                    .bg(style.bg)
                    .border_1()
                    .border_color(style.border)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(th.sz(style.font_base))
                            .text_color(style.text)
                            .child(w.clone()),
                    )
                    .child(
                        div()
                            .id((del_prefix, i))
                            .flex_none()
                            .cursor(CursorStyle::PointingHand)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                apply_chip_remove(this, action, &w_del, cx);
                            }))
                            .child(icon(Icon::Close, 11.0, false, style.icon)),
                    ),
            );
        }
        chips.into_any_element()
    }
}

fn render_manual(
    app: &YeduApp,
    lang: Lang,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let ko = !lang.is_zh();
    let marked: Vec<String> = if ko {
        app.store.known.lang_words_or_empty(lang).marked.clone()
    } else {
        app.store.known.marked.clone()
    };
    let unknown: Vec<String> = if ko {
        app.store.known.lang_words_or_empty(lang).unknown.clone()
    } else {
        app.store.known.unknown.clone()
    };

    let query = app.add_word_input.read(cx).value.trim().to_owned();
    let query_lower = query.to_lowercase();
    let query_folded =
        (lang.is_zh() && app.fold_trad_simp && !query.is_empty()).then(|| anki::fold(&query, true));
    let filtering = !query.is_empty();

    let visible_marked: Vec<String> = if filtering {
        marked
            .iter()
            .filter(|w| matches_vocab_query(w, &query, &query_lower, query_folded.as_deref()))
            .cloned()
            .collect()
    } else {
        marked.clone()
    };
    let visible_unknown: Vec<String> = if filtering {
        unknown
            .iter()
            .filter(|w| matches_vocab_query(w, &query, &query_lower, query_folded.as_deref()))
            .cloned()
            .collect()
    } else {
        unknown.clone()
    };

    let (inner_card_w, avail_content_h) = modal_chip_metrics(window, th);
    let marked_max_h = if unknown.is_empty() {
        (avail_content_h - 128.0 * th.ui_scale).max(240.0 * th.ui_scale)
    } else {
        (avail_content_h * 0.56).clamp(240.0 * th.ui_scale, 340.0 * th.ui_scale)
    };
    let unknown_max_h = 220.0 * th.ui_scale;

    let neutral_style = ChipListStyle {
        bg: th.mantle,
        border: th.hairline,
        text: th.text,
        icon: th.muted,
        font_base: 13.0,
    };
    let unknown_style = ChipListStyle {
        bg: with_alpha(th.red, 0.12),
        border: with_alpha(th.red, 0.35),
        text: th.red_ink,
        icon: th.red_ink,
        font_base: 13.0,
    };

    let chips: gpui::AnyElement = if visible_marked.is_empty() && filtering {
        div()
            .py(px(6.0))
            .text_size(th.sz(12.5))
            .text_color(th.muted)
            .child(format!(
                "No manually marked words matching “{query}”. Press Enter or click + Add word to mark it known."
            ))
            .into_any_element()
    } else {
        render_packed_chip_list(
            app,
            "vocab-manual-marked-list",
            "man-word",
            "man-del",
            visible_marked.clone(),
            inner_card_w,
            marked_max_h,
            neutral_style,
            ChipRemoveAction::ManualKnown(lang),
            th,
            cx,
        )
    };

    let unk_chips: gpui::AnyElement = if visible_unknown.is_empty() && filtering {
        div()
            .py(px(4.0))
            .text_size(th.sz(12.5))
            .text_color(th.muted)
            .child(format!("No marked-unknown words matching “{query}”."))
            .into_any_element()
    } else {
        render_packed_chip_list(
            app,
            "vocab-manual-unknown-list",
            "unk-word",
            "unk-del",
            visible_unknown.clone(),
            inner_card_w,
            unknown_max_h,
            unknown_style,
            ChipRemoveAction::ManualUnknown(lang),
            th,
            cx,
        )
    };

    let marked_kicker = if filtering {
        format!(
            "MANUALLY MARKED KNOWN ({} / {} MATCHING)",
            fmt_int(visible_marked.len() as u64),
            fmt_int(marked.len() as u64)
        )
    } else {
        format!("MANUALLY MARKED KNOWN ({})", fmt_int(marked.len() as u64))
    };

    let mut col = div().flex().flex_col().gap(px(14.0)).child(
        card(th)
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(kicker(marked_kicker, th.muted))
                    .when(!marked.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    button(
                                        "man-export-csv",
                                        "Export .csv",
                                        Some(Icon::Export),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.export_manually_marked_dialog(
                                                lang, false, true, cx,
                                            );
                                        },
                                    )),
                                )
                                .child(
                                    button(
                                        "man-export-txt",
                                        "Export .txt",
                                        Some(Icon::Export),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.export_manually_marked_dialog(
                                                lang, false, false, cx,
                                            );
                                        },
                                    )),
                                )
                                .child(
                                    two_step_danger_button(
                                        "man-clear-all",
                                        "Clear all",
                                        "Confirm clear all?",
                                        Some(Icon::Delete),
                                        app.vocab_clear_armed,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if !this.vocab_clear_armed {
                                                this.vocab_clear_armed = true;
                                                cx.notify();
                                                return;
                                            }
                                            this.vocab_clear_armed = false;
                                            if ko {
                                                let lw = this
                                                    .store
                                                    .known
                                                    .lang_words_mut(lang)
                                                    .expect("not Chinese");
                                                lw.marked.clear();
                                                lw.unknown.clear();
                                            } else {
                                                this.store.known.marked.clear();
                                                this.store.known.unknown.clear();
                                            }
                                            let _ = this.store.known.save();
                                            this.trigger_library_recompute(cx);
                                            this.push_toast(
                                                "Cleared all manual known and unknown marks",
                                                cx,
                                            );
                                        },
                                    )),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(text_input(
                        &app.add_word_input,
                        th,
                        window,
                        cx,
                    )))
                    .child(
                        button(
                            "man-add-btn",
                            "Add word",
                            Some(Icon::Add),
                            ButtonVariant::Primary,
                            false,
                            th,
                        )
                        .h(th.sz(32.0))
                        .px(px(12.0))
                        .on_click(cx.listener(move |this, _, win, cx| {
                            let text = this.add_word_input.read(cx).value.trim().to_owned();
                            if this.add_vocab_manual_word(&text, lang, cx) {
                                this.add_word_input.update(cx, |inp, cx| inp.clear(win, cx));
                            }
                        })),
                    ),
            )
            .child(chips),
    );

    if !unknown.is_empty() {
        let unk_kicker = if filtering {
            format!(
                "MARKED UNKNOWN ({} / {} MATCHING) — CLICK × TO RESTORE",
                fmt_int(visible_unknown.len() as u64),
                fmt_int(unknown.len() as u64)
            )
        } else {
            format!(
                "MARKED UNKNOWN ({}) — CLICK × TO RESTORE",
                fmt_int(unknown.len() as u64)
            )
        };
        col = col.child(
            card(th)
                .p(px(18.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(kicker(unk_kicker, th.red_ink))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    button(
                                        "unk-export-csv",
                                        "Export .csv",
                                        Some(Icon::Export),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.export_manually_marked_dialog(
                                                lang, true, true, cx,
                                            );
                                        },
                                    )),
                                )
                                .child(
                                    button(
                                        "unk-export-txt",
                                        "Export .txt",
                                        Some(Icon::Export),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.export_manually_marked_dialog(
                                                lang, true, false, cx,
                                            );
                                        },
                                    )),
                                ),
                        ),
                )
                .child(unk_chips),
        );
    }
    col
}

fn render_learned(
    app: &YeduApp,
    lang: Lang,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let ko = !lang.is_zh();
    let books: Vec<&known::ReadBook> = app
        .store
        .known
        .read
        .iter()
        .filter(|r| r.lang() == lang)
        .collect();
    let taken_back = if ko {
        &app.store.known.lang_words_or_empty(lang).taken_back
    } else {
        &app.store.known.taken_back
    };

    let mut c = card(th).p(px(18.0)).flex().flex_col().gap(px(8.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(kicker(
                format!("BOOKS MARKED READ ({})", books.len()),
                th.muted,
            ))
            .child(
                button(
                    "lrn-edit-rule",
                    "Edit learning rule…",
                    Some(Icon::Settings),
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .h(th.sz(24.0))
                .px(px(8.0))
                .text_size(th.sz(11.5))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_settings(SettingsPage::Path, cx);
                })),
            ),
    );
    if books.is_empty() {
        c = c.child(
            div()
                .text_size(th.sz(13.0))
                .text_color(th.subtext1)
                .child("Click ✓ beside a book in the Library once you finish reading it."),
        );
    } else {
        for (i, rb) in books.iter().enumerate() {
            let rid = rb.id.clone();
            c = c.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(th.mantle)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(th.sz(13.0))
                                    .text_color(th.text)
                                    .child(rb.title.clone()),
                            )
                            .child(div().text_size(th.sz(11.5)).text_color(th.muted).child(
                                format!(
                                    "{}% of words appearing ≥{}× · {} words learned",
                                    rb.percent,
                                    rb.min_count,
                                    fmt_int(rb.words.len() as u64)
                                ),
                            )),
                    )
                    .child(
                        button(
                            ("lrn-unmark", i),
                            "Unmark",
                            Some(Icon::Close),
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(24.0))
                        .px(px(8.0))
                        .text_size(th.sz(11.5))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.unmark_book_read(&rid);
                            this.trigger_library_recompute(cx);
                        })),
                    ),
            );
        }
    }

    let mut root = div().flex().flex_col().gap(px(14.0)).child(c);

    // Show words taught by books marked read + across-books words (with search, source attribution, exclude, and export)
    let learned_all = app
        .store
        .known
        .learned_reading_words(lang, app.fold_trad_simp, false);
    if !learned_all.is_empty() {
        let lrn_q = app
            .vocab_learned_search_input
            .read(cx)
            .value
            .trim()
            .to_owned();
        let lrn_ql = lrn_q.to_lowercase();
        let lrn_qf = (lang.is_zh() && app.fold_trad_simp && !lrn_q.is_empty())
            .then(|| anki::fold(&lrn_q, true));
        let mut word_source_book: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for rb in app.store.known.read.iter().filter(|b| b.lang() == lang) {
            for w in &rb.words {
                word_source_book
                    .entry(w.clone())
                    .or_insert_with(|| rb.title.clone());
            }
        }
        let learned_words: Vec<String> = learned_all
            .iter()
            .filter(|w| {
                if lrn_q.is_empty() {
                    return true;
                }
                matches_vocab_query(w, &lrn_q, &lrn_ql, lrn_qf.as_deref())
                    || word_source_book
                        .get(*w)
                        .is_some_and(|t| t.to_lowercase().contains(&lrn_ql))
            })
            .cloned()
            .collect();
        let (inner_card_w, _) = modal_chip_metrics(window, th);
        let learned_style = ChipListStyle {
            bg: th.mantle,
            border: th.hairline,
            text: th.text,
            icon: th.muted,
            font_base: 12.5,
        };
        let chips = if lrn_q.is_empty() {
            render_packed_chip_list(
                app,
                "vocab-learned-words-list",
                "lrn-w",
                "lrn-w-ex",
                learned_words.clone(),
                inner_card_w,
                340.0 * th.ui_scale,
                learned_style,
                ChipRemoveAction::LearnedExclude(lang),
                th,
                cx,
            )
        } else {
            let mut rows = div().flex().flex_col().gap(px(4.0));
            for (i, w) in learned_words.iter().take(60).enumerate() {
                let src = word_source_book
                    .get(w)
                    .map(String::as_str)
                    .unwrap_or("Across books");
                let w_ex = w.clone();
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(th.mantle)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(th.sz(13.0))
                                        .text_color(th.text)
                                        .child(w.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(th.sz(11.0))
                                        .text_color(th.muted)
                                        .child(format!("from {src}")),
                                ),
                        )
                        .child(
                            button(
                                ("lrn-f-ex", i),
                                "Exclude",
                                None,
                                ButtonVariant::Ghost,
                                false,
                                th,
                            )
                            .h(th.sz(22.0))
                            .px(px(6.0))
                            .text_size(th.sz(11.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    apply_chip_remove(
                                        this,
                                        ChipRemoveAction::LearnedExclude(lang),
                                        &w_ex,
                                        cx,
                                    );
                                },
                            )),
                        ),
                );
            }
            rows.into_any_element()
        };
        root = root.child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(kicker(
                            format!(
                                "WORDS LEARNED FROM READING ({} / {} · CLICK × TO EXCLUDE)",
                                fmt_int(learned_words.len() as u64),
                                fmt_int(learned_all.len() as u64)
                            ),
                            th.muted,
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    button(
                                        "lrn-export-csv",
                                        "Export .csv",
                                        Some(Icon::Export),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.export_learned_reading_dialog(lang, true, cx);
                                        },
                                    )),
                                )
                                .child(
                                    button(
                                        "lrn-export-txt",
                                        "Export .txt",
                                        Some(Icon::Export),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.export_learned_reading_dialog(lang, false, cx);
                                        },
                                    )),
                                ),
                        ),
                )
                .child(text_input(&app.vocab_learned_search_input, th, window, cx))
                .child(chips),
        );
    }

    if !taken_back.is_empty() {
        let mut ex_chips = div().flex().flex_wrap().gap(px(5.0));
        for (i, w) in taken_back.iter().enumerate() {
            let w_res = w.clone();
            ex_chips = ex_chips.child(
                div()
                    .id(("lrn-ex", i))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(6.0))
                    .bg(with_alpha(th.peach, 0.14))
                    .text_size(th.sz(12.5))
                    .text_color(th.peach_ink)
                    .child(w.clone())
                    .child(
                        div()
                            .id(("lrn-ex-res", i))
                            .cursor(CursorStyle::PointingHand)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if ko {
                                    this.store
                                        .known
                                        .lang_words_mut(lang)
                                        .expect("not Chinese")
                                        .taken_back
                                        .retain(|x| x != &w_res);
                                } else {
                                    this.store.known.taken_back.retain(|x| x != &w_res);
                                }
                                let _ = this.store.known.save();
                                this.trigger_library_recompute(cx);
                            }))
                            .child(icon(Icon::Close, 10.0, false, th.peach_ink)),
                    ),
            );
        }
        root = root.child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(kicker(
                    format!(
                        "EXCLUDED READING WORDS ({}) — CLICK × TO RESTORE",
                        taken_back.len()
                    ),
                    th.peach_ink,
                ))
                .child(ex_chips),
        );
    }

    root
}

fn render_looked_up(
    app: &YeduApp,
    lang: Lang,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let ko = !lang.is_zh();
    let mut lookups = rs::lookups(lang);
    lookups.sort_by_key(|l| std::cmp::Reverse(l.count));
    let min_c = app.lookup_min_count;
    let hide_known = app.lookup_hide_known;
    let lu_q = app
        .vocab_looked_search_input
        .read(cx)
        .value
        .trim()
        .to_owned();
    let lu_ql = lu_q.to_lowercase();
    let lu_qf =
        (lang.is_zh() && app.fold_trad_simp && !lu_q.is_empty()).then(|| anki::fold(&lu_q, true));
    let book_titles: std::collections::HashMap<String, String> = app
        .store
        .history
        .all()
        .map(|e| (e.id.clone(), e.title.clone()))
        .collect();
    let marked_set: std::collections::HashSet<&str> = if ko {
        app.store
            .known
            .lang_words_or_empty(lang)
            .marked
            .iter()
            .map(String::as_str)
            .collect()
    } else {
        app.store.known.marked.iter().map(String::as_str).collect()
    };
    lookups.retain(|l| {
        l.count >= min_c
            && (!hide_known
                || (!marked_set.contains(l.word.as_str())
                    && app.word_known_state(&l.word, lang) == crate::app::WordKnownState::Unknown))
            && (lu_q.is_empty()
                || matches_vocab_query(&l.word, &lu_q, &lu_ql, lu_qf.as_deref())
                || book_titles
                    .get(&l.book)
                    .is_some_and(|t| t.to_lowercase().contains(&lu_ql)))
    });

    let mut c = card(th)
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(kicker(
                    format!("LOOKED UP WORDS ({})", lookups.len()),
                    th.muted,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            segmented_track(th)
                                .child(segmented_item("lu-m1", "1×+", min_c == 1, th).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.lookup_min_count = 1;
                                        cx.notify();
                                    }),
                                ))
                                .child(segmented_item("lu-m2", "2×+", min_c == 2, th).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.lookup_min_count = 2;
                                        cx.notify();
                                    }),
                                ))
                                .child(segmented_item("lu-m3", "3×+", min_c == 3, th).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.lookup_min_count = 3;
                                        cx.notify();
                                    }),
                                ))
                                .child(segmented_item("lu-m5", "5×+", min_c == 5, th).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.lookup_min_count = 5;
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            button(
                                "lu-hide-known",
                                if hide_known {
                                    "Hiding known"
                                } else {
                                    "Hide known"
                                },
                                Some(if hide_known {
                                    Icon::Confirm
                                } else {
                                    Icon::Hidden
                                }),
                                if hide_known {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(9.0))
                            .text_size(th.sz(11.5))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.lookup_hide_known = !this.lookup_hide_known;
                                cx.notify();
                            })),
                        ),
                ),
        )
        .child(text_input(&app.vocab_looked_search_input, th, window, cx));

    if lookups.is_empty() {
        c = c.child(
            div()
                .text_size(th.sz(13.0))
                .text_color(th.subtext1)
                .child("No lookup history matches the current filter."),
        );
    } else {
        let fmt_unix_day = |secs: u64| -> String {
            if secs == 0 {
                return String::new();
            }
            let days = (secs / 86_400) as i64;
            let z = days + 719_468;
            let era = z.div_euclid(146_097);
            let doe = z.rem_euclid(146_097) as u64;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
            let y = yoe as i64 + era * 400;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            let year = if m <= 2 { y + 1 } else { y };
            format!("{year:04}-{m:02}-{d:02}")
        };
        type LookupRowData = (String, u32, bool, String, String);
        let row_data: std::sync::Arc<Vec<LookupRowData>> = std::sync::Arc::new(
            lookups
                .iter()
                .map(|l| {
                    (
                        l.word.clone(),
                        l.count,
                        marked_set.contains(l.word.as_str()),
                        book_titles.get(&l.book).cloned().unwrap_or_default(),
                        fmt_unix_day(l.last),
                    )
                })
                .collect(),
        );
        let total = row_data.len();
        let row_h = (44.0 * th.ui_scale).round();
        let list_h = ((total as f32) * row_h).min(420.0 * th.ui_scale);
        let th_c = *th;
        let ent = cx.entity().clone();
        let list_el = bind_nested_uniform_list_scroll(
            gpui::uniform_list("vocab-looked-up-list", total, move |range, _win, _cx| {
                let mut out = Vec::with_capacity(range.len());
                for i in range {
                    let Some((word, count, is_marked, book_title, last_date)) = row_data.get(i)
                    else {
                        continue;
                    };
                    let w_mark = word.clone();
                    let w_unmark = word.clone();
                    let w_forget = word.clone();
                    let is_marked = *is_marked;
                    let ent_mark = ent.clone();
                    let ent_unmark = ent.clone();
                    let ent_forget = ent.clone();
                    let meta_text = match (book_title.is_empty(), last_date.is_empty()) {
                        (false, false) => format!("{count}× · {book_title} · {last_date}"),
                        (false, true) => format!("{count}× · {book_title}"),
                        (true, false) => format!("{count}× · {last_date}"),
                        (true, true) => format!("{count}×"),
                    };
                    out.push(
                        div()
                            .w_full()
                            .pb(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded(px(7.0))
                                    .bg(th_c.mantle)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(th_c.sz(14.0))
                                                    .text_color(th_c.text)
                                                    .child(word.clone()),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(th_c.sz(11.0))
                                                    .text_color(th_c.muted)
                                                    .child(meta_text),
                                            )
                                            .when(is_marked, |d| {
                                                d.child(pill_badge(
                                                    "Known",
                                                    th_c.green,
                                                    th_c.green_ink,
                                                    th_c.dark,
                                                ))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .when(is_marked, |d| {
                                                d.child(
                                                    button(
                                                        ("lu-unmark", i),
                                                        "Unmark",
                                                        Some(Icon::MarkUnknown),
                                                        ButtonVariant::Ghost,
                                                        false,
                                                        &th_c,
                                                    )
                                                    .h(th_c.sz(26.0))
                                                    .px(th_c.sz(8.0))
                                                    .text_size(th_c.sz(11.5))
                                                    .on_click(move |_, _, cx| {
                                                        ent_unmark.update(cx, |this, cx| {
                                                            this.mark_word_unknown(
                                                                &w_unmark, lang, cx,
                                                            );
                                                        });
                                                    }),
                                                )
                                            })
                                            .when(!is_marked, |d| {
                                                d.child(
                                                    button(
                                                        ("lu-mark", i),
                                                        "Known",
                                                        Some(Icon::KnownWord),
                                                        ButtonVariant::Secondary,
                                                        false,
                                                        &th_c,
                                                    )
                                                    .h(th_c.sz(26.0))
                                                    .px(th_c.sz(8.0))
                                                    .text_size(th_c.sz(11.5))
                                                    .on_click(move |_, _, cx| {
                                                        ent_mark.update(cx, |this, cx| {
                                                            if ko {
                                                                this.store
                                                                    .known
                                                                    .mark_lang(lang, &w_mark, true);
                                                                let _ = this.store.known.save();
                                                                this.trigger_library_recompute(cx);
                                                                this.push_toast(
                                                                    format!(
                                                                        "Marked “{w_mark}” known"
                                                                    ),
                                                                    cx,
                                                                );
                                                            } else {
                                                                this.mark_word_known_for(
                                                                    &w_mark,
                                                                    Lang::Zh,
                                                                    cx,
                                                                );
                                                            }
                                                        });
                                                    }),
                                                )
                                            })
                                            .child(
                                                button(
                                                    ("lu-forget", i),
                                                    "Forget",
                                                    Some(Icon::Delete),
                                                    ButtonVariant::Ghost,
                                                    false,
                                                    &th_c,
                                                )
                                                .h(th_c.sz(26.0))
                                                .px(th_c.sz(8.0))
                                                .text_size(th_c.sz(11.5))
                                                .on_click(move |_, _, cx| {
                                                    ent_forget.update(cx, |this, cx| {
                                                        rs::forget_lookup(&w_forget, lang);
                                                        let _ = rs::save();
                                                        this.push_toast(
                                                            format!("Forgot lookup “{w_forget}”"),
                                                            cx,
                                                        );
                                                    });
                                                }),
                                            ),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
                out
            })
            .w_full()
            .h(px(list_h)),
            app.nested_list_scroll("vocab-looked-up-list"),
        );
        c = c.child(list_el);
    }
    c
}

fn render_names(
    app: &YeduApp,
    lang: Lang,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let ko = !lang.is_zh();
    let names: Vec<String> = if ko {
        app.store.known.lang_words_or_empty(lang).names.clone()
    } else {
        cached_user_dict_words()
    };
    let query = app.add_word_input.read(cx).value.trim().to_owned();
    let query_lower = query.to_lowercase();
    let query_folded =
        (lang.is_zh() && app.fold_trad_simp && !query.is_empty()).then(|| anki::fold(&query, true));
    let filtering = !query.is_empty();
    let visible_names: Vec<String> = if filtering {
        names
            .iter()
            .filter(|w| matches_vocab_query(w, &query, &query_lower, query_folded.as_deref()))
            .cloned()
            .collect()
    } else {
        names.clone()
    };

    let (inner_card_w, avail_content_h) = modal_chip_metrics(window, th);
    let max_list_h = (avail_content_h - 128.0 * th.ui_scale).max(240.0 * th.ui_scale);
    let style = ChipListStyle {
        bg: th.mantle,
        border: th.hairline,
        text: th.text,
        icon: th.muted,
        font_base: 13.0,
    };

    let chips: gpui::AnyElement = if visible_names.is_empty() && filtering {
        div()
            .py(px(6.0))
            .text_size(th.sz(12.5))
            .text_color(th.muted)
            .child(format!(
                "No custom names matching “{query}”. Press Enter or click + Add name to add it."
            ))
            .into_any_element()
    } else {
        render_packed_chip_list(
            app,
            "vocab-names-list",
            "name-chip",
            "name-del",
            visible_names.clone(),
            inner_card_w,
            max_list_h,
            style,
            ChipRemoveAction::Name(lang),
            th,
            cx,
        )
    };

    let names_kicker = if filtering {
        format!(
            "NAMES & TERMS ({} / {} MATCHING)",
            fmt_int(visible_names.len() as u64),
            fmt_int(names.len() as u64)
        )
    } else {
        format!("NAMES & TERMS ({})", fmt_int(names.len() as u64))
    };

    card(th)
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(kicker(names_kicker, th.muted))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button(
                                "names-export",
                                "Export…",
                                Some(Icon::Export),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(9.0))
                            .text_size(th.sz(11.5))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.export_user_dict_dialog(cx);
                            })),
                        )
                        .when(!names.is_empty(), |d| {
                            d.child(
                                two_step_danger_button(
                                    "names-clear",
                                    "Remove all",
                                    "Confirm remove all?",
                                    Some(Icon::Delete),
                                    app.names_clear_armed,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(px(9.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if !this.names_clear_armed {
                                            this.names_clear_armed = true;
                                            cx.notify();
                                            return;
                                        }
                                        this.names_clear_armed = false;
                                        if ko {
                                            this.store
                                                .known
                                                .lang_words_mut(lang)
                                                .expect("not Chinese")
                                                .names
                                                .clear();
                                            let _ = this.store.known.save();
                                        } else {
                                            let _ = hanstat::save_user_dict(&[]);
                                            invalidate_user_dict_cache();
                                            this.user_names.clear();
                                        }
                                        this.auto_refresh_done_key = None;
                                        crate::reader_state::invalidate_word_mark_cache();
                                        this.trigger_library_recompute(cx);
                                        this.push_toast("Removed all custom names & terms", cx);
                                    },
                                )),
                            )
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(div().flex_1().min_w_0().child(text_input(
                    &app.add_word_input,
                    th,
                    window,
                    cx,
                )))
                .child(
                    button(
                        "name-add-btn",
                        "Add name",
                        Some(Icon::ProperName),
                        ButtonVariant::Primary,
                        false,
                        th,
                    )
                    .h(th.sz(32.0))
                    .px(px(12.0))
                    .on_click(cx.listener(move |this, _, win, cx| {
                        let raw = this.add_word_input.read(cx).value.clone();
                        let terms: Vec<&str> = raw
                            .split(['\n', '\r', ',', '、', ';', '\t'])
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect();
                        let mut added = 0usize;
                        for term in terms {
                            if this.add_vocab_name(term, lang, cx) {
                                added += 1;
                            }
                        }
                        if added > 0 {
                            this.add_word_input.update(cx, |inp, cx| inp.clear(win, cx));
                        }
                    })),
                ),
        )
        .child(chips)
}

pub struct SavedManager {
    pub page: usize,
    pub entries: Vec<hanstat_reading_core::saved_words::Entry>,
    pub selected: std::collections::BTreeSet<String>,
    pub detail: Option<String>,
    pub inputs: [gpui::Entity<crate::text_input::TextInput>; 5],
    pub error: Option<String>,
    /// Moments of input during this visit, for the time spent on cards.
    touches: Vec<i64>,
    /// The card-making page those belong to.
    page_now: Option<(&'static str, Lang)>,
    visit: u64,
}
impl SavedManager {
    fn end_visit(&mut self) {
        let touches = std::mem::take(&mut self.touches);
        if let Some((source, lang)) = self.page_now.take()
            && touches.len() > 1
        {
            hanstat::progress_history::send(serde_json::json!({"op":"mining","lang":lang.tag(),
                "source":source,"touches":touches,"clock":hanstat::progress_history::stamp()}))
        }
    }
    pub fn new(cx: &mut Context<YeduApp>) -> Self {
        let inputs = [
            "Search saved words…",
            "Book title or ID…",
            "From YYYY-MM-DD",
            "Through YYYY-MM-DD",
            "Personal note / custom definition…",
        ]
        .map(|hint| {
            let parent = cx.entity().downgrade();
            cx.new(|cx| {
                crate::text_input::TextInput::new(hint, None, cx).on_change(move |_, _, cx| {
                    let _ = parent.update(cx, |_, cx| cx.notify());
                })
            })
        });
        Self {
            page: 0,
            entries: Vec::new(),
            selected: Default::default(),
            detail: None,
            inputs,
            error: None,
            touches: Vec::new(),
            page_now: None,
            visit: 0,
        }
    }
}
impl YeduApp {
    /// The card-making page on screen.
    fn mining_page(&self) -> Option<(&'static str, Lang)> {
        match self.active_modal {
            Some(ActiveModal::Vocabulary) if self.vocab_page == VocabPage::Saved => {
                Some(("saved words", self.vocab_lang))
            }
            Some(ActiveModal::AnkiCardPreview) => {
                Some(("card editor", self.anki_card_preview.as_ref()?.data.lang))
            }
            _ => None,
        }
    }
    /// Input on a card-making page. The visit is stored when the page closes
    /// or changes, or after a minute without input.
    fn mining_touch(&mut self, cx: &mut Context<Self>) {
        let page = self.mining_page();
        let now = (rs::now() * 1000.) as i64;
        let state = &mut self.saved_manager;
        if state.touches.last().is_some_and(|t| now - t < 1000) {
            return;
        }
        if state.page_now != page {
            state.end_visit();
        }
        state.page_now = page;
        state.touches.push(now);
        if state.touches.len() > 1 {
            return;
        }
        state.visit += 1;
        let visit = state.visit;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let done = this.update(cx, |app, _| {
                    let now = (rs::now() * 1000.) as i64;
                    let page = app.mining_page();
                    let state = &mut app.saved_manager;
                    if state.visit != visit {
                        return true;
                    }
                    let idle = state.touches.last().is_none_or(|t| now - t > 60_000);
                    let over = idle || page != state.page_now;
                    if over {
                        state.end_visit()
                    }
                    over
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }
    pub fn reload_saved_manager(&mut self, cx: &mut Context<Self>) {
        match crate::saved_words::list() {
            Ok(items) => {
                self.saved_manager.entries = items;
                self.saved_manager.error = None;
            }
            Err(e) => self.saved_manager.error = Some(e),
        }
        self.saved_words = crate::saved_words::words().unwrap_or_default();
        cx.notify();
    }
}
/// Counts input on `page` as time spent on cards.
pub(crate) fn minding(page: impl IntoElement, cx: &mut Context<YeduApp>) -> Div {
    div()
        .on_mouse_move(cx.listener(|app, _, _, cx| app.mining_touch(cx)))
        .on_any_mouse_down(cx.listener(|app, _, _, cx| app.mining_touch(cx)))
        .on_scroll_wheel(cx.listener(|app, _, _, cx| app.mining_touch(cx)))
        .capture_key_down(cx.listener(|app, _, _, cx| app.mining_touch(cx)))
        .child(page)
}
fn render_saved(
    app: &YeduApp,
    lang: Lang,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let state = &app.saved_manager;
    let filter = hanstat_reading_core::saved_words::Filter {
        query: state.inputs[0].read(cx).value.clone(),
        language: lang.tag().into(),
        book: state.inputs[1].read(cx).value.clone(),
        from: state.inputs[2].read(cx).value.clone(),
        to: state.inputs[3].read(cx).value.clone(),
    };
    let entries: Vec<_> = state
        .entries
        .iter()
        .filter(|e| filter.matches(e))
        .cloned()
        .collect();
    let export = entries.clone();
    let shown: Vec<_> = entries.iter().map(|e| e.word.clone()).collect();
    let selected = state.selected.clone();
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(kicker(format!("SAVED WORDS ({})", entries.len()), th.muted));
    for input in &state.inputs[..4] {
        body = body.child(text_input(input, th, window, cx));
    }
    if let Some(error) = &state.error {
        body = body.child(error.clone());
    }
    body = body.child(
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(
                button(
                    "saved-select",
                    "Select shown",
                    Some(Icon::Selected),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .on_click(cx.listener(move |a, _, _, cx| {
                    a.saved_manager.selected.extend(shown.clone());
                    cx.notify();
                })),
            )
            .child(
                button(
                    "saved-clear",
                    "Clear selection",
                    Some(Icon::Close),
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .on_click(cx.listener(|a, _, _, cx| {
                    a.saved_manager.selected.clear();
                    cx.notify();
                })),
            )
            .child(
                button(
                    "saved-delete",
                    "Delete selected",
                    Some(Icon::Delete),
                    ButtonVariant::Secondary,
                    selected.is_empty(),
                    th,
                )
                .on_click(cx.listener(move |a, _, _, cx| {
                    for word in &selected {
                        if let Err(e) = crate::saved_words::delete_word(word) {
                            a.push_toast(e, cx);
                        }
                    }
                    a.saved_manager.selected.clear();
                    a.saved_manager.detail = None;
                    a.reload_saved_manager(cx);
                })),
            )
            .child(
                button(
                    "saved-export",
                    "Export filtered CSV",
                    Some(Icon::Export),
                    ButtonVariant::Secondary,
                    entries.is_empty(),
                    th,
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    let csv = hanstat_reading_core::saved_words::csv(&export);
                    cx.spawn(async move |this, cx| {
                        if let Some(file) = rfd::AsyncFileDialog::new()
                            .set_file_name("saved-words.csv")
                            .save_file()
                            .await
                        {
                            let result = cx
                                .background_executor()
                                .spawn(async move { std::fs::write(file.path(), csv) })
                                .await;
                            let _ = this.update(cx, |a, cx| {
                                a.push_toast(
                                    match result {
                                        Ok(_) => "Exported saved words".into(),
                                        Err(e) => e.to_string(),
                                    },
                                    cx,
                                );
                            });
                        }
                    })
                    .detach();
                })),
            ),
    );
    if let Some(entry) = state
        .entries
        .iter()
        .find(|e| Some(&e.word) == state.detail.as_ref())
    {
        let word = entry.word.clone();
        let data = crate::dict_popup::AnkiCardData {
            headword: entry
                .fields
                .get("headword")
                .cloned()
                .unwrap_or_else(|| word.clone()),
            book_word: word.clone(),
            lang,
            reading: entry.fields.get("reading").cloned().unwrap_or_default(),
            typed_definition: entry
                .fields
                .get("custom_definition")
                .or_else(|| entry.fields.get("definition"))
                .cloned()
                .unwrap_or_default(),
            book_title: entry.fields.get("book").cloned().unwrap_or_default(),
            cloze: hanstat_review::make::cloze_around(
                entry.fields.get("sentence").map_or("", String::as_str),
                &word,
            ),
            ..Default::default()
        };
        let lookup_count = rs::lookups(lang)
            .into_iter()
            .find(|l| l.word == entry.word)
            .map(|l| l.count)
            .unwrap_or(0);
        let level_label = if lang.is_zh() {
            hanstat_reading_core::vocab::word_level(
                hanstat_reading_core::vocab::Curriculum::Hsk2025,
                &entry.word,
            )
            .map(|lv| format!("HSK {lv}"))
        } else if lang.is_ja() {
            hanstat::japanese::level_or_frequency_band(&entry.word).map(|(lv, approx)| {
                if approx {
                    format!("≈ {}", hanstat::japanese::level_name(lv))
                } else {
                    format!("JLPT {}", hanstat::japanese::level_name(lv))
                }
            })
        } else if lang.is_ko() {
            hanstat::korean::curriculum_level(&entry.word).map(|lv| format!("NIKL {lv}"))
        } else {
            hanstat_reading_core::vocab::Curriculum::for_european(lang).and_then(|curr| {
                hanstat_reading_core::vocab::word_level(curr, &entry.word)
                    .map(|lv| format!("≈ CEFR {}", hanstat_reading_core::vocab::cefr_name(lv)))
            })
        };
        let mut detail = card(th).p(px(12.)).flex().flex_col().gap(px(8.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(th.sz(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child(entry.word.clone()),
                )
                .when(lookup_count > 0, |d| {
                    d.child(pill_badge(
                        format!("Looked up {lookup_count}×"),
                        th.blue,
                        th.blue_ink,
                        th.dark,
                    ))
                })
                .when_some(level_label, |d, lv| {
                    d.child(pill_badge(lv, th.mauve, th.mauve_ink, th.dark))
                }),
        );
        for (key, value) in &entry.fields {
            detail = detail.child(format!("{} · {}", key.replace('_', " "), value));
        }
        let del_word = word.clone();
        let own_cards = app.cards_go(lang) != Some(hanstat_review::make::Goes::Anki);
        detail = detail
            .child(text_input(&state.inputs[4], th, window, cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        button(
                            "saved-note",
                            "Save note",
                            Some(Icon::Confirm),
                            ButtonVariant::Primary,
                            false,
                            th,
                        )
                        .on_click(cx.listener(move |a, _, _, cx| {
                            let note = a.saved_manager.inputs[4].read(cx).value.clone();
                            if let Err(e) = crate::saved_words::edit_note(&word, &note) {
                                a.push_toast(e, cx);
                            }
                            a.reload_saved_manager(cx);
                        })),
                    )
                    .child(
                        button(
                            "saved-anki",
                            if own_cards {
                                "Make a card"
                            } else {
                                "Send to Anki"
                            },
                            Some(Icon::AddCard),
                            ButtonVariant::Secondary,
                            false,
                            th,
                        )
                        .on_click(cx.listener(move |a, _, _, cx| {
                            if own_cards {
                                let mut card = a.card_of(data.clone(), None, None, None);
                                card.look_up = true;
                                a.make_card(card, None, cx);
                            } else {
                                a.open_anki_card_preview(data.clone(), None, None, None, cx);
                            }
                        })),
                    )
                    .child(
                        button(
                            "saved-delete-one",
                            "Delete word",
                            Some(Icon::Delete),
                            ButtonVariant::Danger,
                            false,
                            th,
                        )
                        .on_click(cx.listener(move |a, _, _, cx| {
                            if let Err(e) = crate::saved_words::delete_word(&del_word) {
                                a.push_toast(e, cx);
                            }
                            a.saved_manager.selected.remove(&del_word);
                            a.saved_manager.detail = None;
                            a.reload_saved_manager(cx);
                        })),
                    )
                    .child(
                        button(
                            "saved-detail-close",
                            "Close",
                            Some(Icon::Close),
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.saved_manager.detail = None;
                            cx.notify();
                        })),
                    ),
            );
        body = body.child(detail);
    }
    let pages = entries.len().div_ceil(100).max(1);
    let page = state.page.min(pages - 1);
    body = body.child(
        div()
            .flex()
            .gap(px(8.))
            .child(
                button(
                    "saved-previous",
                    "Previous",
                    Some(Icon::Previous),
                    ButtonVariant::Ghost,
                    page == 0,
                    th,
                )
                .on_click(cx.listener(|a, _, _, cx| {
                    a.saved_manager.page = a.saved_manager.page.saturating_sub(1);
                    cx.notify();
                })),
            )
            .child(format!("Page {} / {}", page + 1, pages))
            .child(
                button(
                    "saved-next",
                    "Next",
                    Some(Icon::Next),
                    ButtonVariant::Ghost,
                    page + 1 >= pages,
                    th,
                )
                .on_click(cx.listener(move |a, _, _, cx| {
                    a.saved_manager.page = (page + 1).min(pages - 1);
                    cx.notify();
                })),
            ),
    );
    for (index, entry) in entries.into_iter().enumerate().skip(page * 100).take(100) {
        let word = entry.word.clone();
        let open_word = word.clone();
        let note = entry
            .fields
            .get("custom_definition")
            .cloned()
            .unwrap_or_default();
        let checked = state.selected.contains(&word);
        body = body.child(
            div()
                .flex()
                .gap(px(8.))
                .child(
                    button(
                        ("saved-check", index),
                        "",
                        Some(if checked {
                            Icon::Selected
                        } else {
                            Icon::Unselected
                        }),
                        ButtonVariant::Ghost,
                        false,
                        th,
                    )
                    .on_click(cx.listener(move |a, _, _, cx| {
                        if !a.saved_manager.selected.remove(&word) {
                            a.saved_manager.selected.insert(word.clone());
                        }
                        cx.notify();
                    })),
                )
                .child(
                    button(
                        ("saved-open", index),
                        entry.word,
                        None,
                        ButtonVariant::Ghost,
                        false,
                        th,
                    )
                    .on_click(cx.listener(move |a, _, _, cx| {
                        a.saved_manager.detail = Some(open_word.clone());
                        a.saved_manager.inputs[4].update(cx, |i, cx| {
                            i.set_value(note.clone());
                            cx.notify();
                        });
                        cx.notify();
                    })),
                ),
        );
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_chip_rows_fills_card_width_for_cjk_and_wraps_long_words() {
        assert!(pack_chip_rows(&[], 620.0, 13.0, 6.0, 1.0).is_empty());

        let zh: Vec<String> = vec![
            "生活",
            "看到",
            "听到",
            "首",
            "秘密",
            "山",
            "死",
            "花果山",
            "跳",
            "亲爱",
            "成为",
            "来到",
            "每天",
            "洞",
            "石",
            "美丽",
            "长生",
            "上天",
            "光",
            "喊",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let rows = pack_chip_rows(&zh, 624.0, 13.0, 6.0, 1.0);
        // Should pack 8+ short Chinese words per row (far denser than old hardcoded 5).
        assert!(
            rows[0].len() >= 8,
            "first row only had {} chips",
            rows[0].len()
        );
        assert_eq!(rows.iter().map(|r| r.len()).sum::<usize>(), zh.len());

        // Very long European words should never clip — they wrap cleanly and at least 1 per row.
        let de: Vec<String> = vec![
            "Donaudampfschifffahrtsgesellschaftskapitän",
            "Geschwindigkeit",
            "Sehenswürdigkeit",
            "Verantwortung",
            "Haus",
            "Buch",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let de_rows = pack_chip_rows(&de, 624.0, 13.0, 6.0, 1.0);
        assert_eq!(de_rows.iter().map(|r| r.len()).sum::<usize>(), de.len());
        for row in &de_rows {
            assert!(!row.is_empty());
            if row.len() > 1 {
                let total_w: f32 = row
                    .clone()
                    .map(|i| estimate_chip_width(&de[i], 13.0, 1.0))
                    .sum::<f32>()
                    + 6.0 * (row.len() - 1) as f32;
                assert!(total_w <= 624.0 + 0.01, "row overflowed: {total_w}");
            }
        }
    }

    #[test]
    fn matches_vocab_query_handles_case_and_trad_simp() {
        let q = "说话";
        let ql = q.to_lowercase();
        let qf = anki::fold(q, true);
        assert!(matches_vocab_query("說話", q, &ql, Some(&qf)));
        assert!(matches_vocab_query("说话", q, &ql, Some(&qf)));
        assert!(!matches_vocab_query("花果山", q, &ql, Some(&qf)));

        assert!(matches_vocab_query("Haus", "haus", "haus", None));
    }
}
