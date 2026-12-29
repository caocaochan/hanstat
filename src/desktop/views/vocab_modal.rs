//! Vocabulary Manager modal with full language support:
//! 1. Known words (Overview: combined totals, Anki status link, Traditional↔Simplified matching,
//!    and a unified virtualized All Known Words browser)
//! 2. Vocabulary levels (Chinese curriculum selector: HSK 3.0 2025, HSK 3.0 2021, HSK 2.0 2012, TOCFL 2024;
//!    Korean NIKL 1–6; Japanese JLPT N5–N1; CEFR A1–C2)
//! 3. Imported lists (multi-file import via canonical parser + Remove per list)
//! 4. Manually marked (virtualized list with Known/Unknown sub-tabs, smart search/add, sort,
//!    bulk selection, undo, and scoped Clear all)
//! 5. Learned from reading (books marked read + unified virtualized Learned/Excluded list with
//!    book attribution, search, sort, bulk selection, and undo)
//! 6. Looked up (framed virtualized list, min-count filter, hide-known toggle, + Known, Forget)
//! 7. Saved words (collapsible filters, framed virtualized list, bulk delete, structured detail card)
//! 8. Notes & passages of all books (`views/notes.rs`)
//! 9. Names & terms (smart search/batch-add, framed virtualized list, sort, bulk remove, undo, Export)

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VocabListSort {
    #[default]
    Recent,
    Alpha,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ManualSubTab {
    #[default]
    Known,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LearnedSubTab {
    #[default]
    Learned,
    Excluded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VocabUndoKind {
    ManualKnown(Lang),
    ManualUnknown(Lang),
    LearnedExclude(Lang),
    LearnedRestore(Lang),
    Name(Lang),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VocabUndo {
    pub kind: VocabUndoKind,
    pub words: Vec<String>,
}

#[derive(Default)]
pub struct VocabModalState {
    pub sort: VocabListSort,
    pub manual_tab: ManualSubTab,
    pub learned_tab: LearnedSubTab,
    pub selected: std::collections::BTreeSet<String>,
    pub undo: Option<VocabUndo>,
    pub saved_filters_open: bool,
}

impl VocabModalState {
    pub fn reset_for_context(&mut self) {
        self.selected.clear();
        self.undo = None;
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }
}

/// Split pasted or typed text on newlines, commas (ASCII/CJK), semicolons, and tabs,
/// preserving first-seen order without duplicates.
pub fn parse_batch_terms(raw: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for part in raw.split(['\n', '\r', ',', '，', '、', ';', '；', '\t']) {
        let trimmed = part.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

/// Compute available content height inside the `940×660` Vocabulary modal,
/// clamping to the actual window viewport when smaller.
fn modal_content_height(window: &Window, th: &YeduTheme) -> f32 {
    let vp = window.viewport_size();
    let vp_h: f32 = vp.height.into();
    let modal_h = (660.0 * th.ui_scale).min((vp_h - 48.0).max(420.0));
    // Title bar (48*s) + content scroll padding (44).
    (modal_h - 48.0 * th.ui_scale - 44.0).max(280.0)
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
                    this.vocab_ui.reset_for_context();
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
                    this.vocab_ui.reset_for_context();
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
                    this.vocab_clear_armed = false;
                    this.names_clear_armed = false;
                    this.vocab_ui.reset_for_context();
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
    let row_h = (38.0 * th.ui_scale).round();
    let list_h = ((shown_n as f32) * row_h).min(290.0 * th.ui_scale);
    let all_browser_body: gpui::AnyElement = if shown_n == 0 {
        div()
            .w_full()
            .rounded(px(9.0))
            .bg(th.mantle)
            .border_1()
            .border_color(th.hairline)
            .py(px(18.0))
            .px(px(14.0))
            .text_center()
            .text_size(th.sz(12.5))
            .text_color(th.muted)
            .child(if all_q.is_empty() {
                "No known words yet for this language."
            } else {
                "No known words match your search."
            })
            .into_any_element()
    } else {
        div()
            .w_full()
            .rounded(px(9.0))
            .bg(th.mantle)
            .border_1()
            .border_color(th.hairline)
            .overflow_hidden()
            .child(bind_nested_uniform_list_scroll(
                gpui::uniform_list("vocab-all-known-list", shown_n, move |range, _win, _cx| {
                    let mut out = Vec::with_capacity(range.len());
                    for i in range {
                        let Some((word, src, removable)) = row_arc.get(i) else {
                            continue;
                        };
                        let w_rm = word.clone();
                        let ent_rm = ent_c.clone();
                        let hover = th_c.hover_fill;
                        out.push(
                            div()
                                .id(("all-known-row", i))
                                .w_full()
                                .h(px(row_h))
                                .px(px(12.0))
                                .when(i + 1 < shown_n, |d| {
                                    d.border_b_1().border_color(with_alpha(th_c.hairline, 0.45))
                                })
                                .hover(move |s| s.bg(hover))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(th_c.sz(13.5))
                                                .font_weight(FontWeight::MEDIUM)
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
                                            Some(Icon::MarkUnknown),
                                            ButtonVariant::Ghost,
                                            false,
                                            &th_c,
                                        )
                                        .h(th_c.sz(24.0))
                                        .px(px(8.0))
                                        .text_size(th_c.sz(11.5))
                                        .on_click(
                                            move |_, _, cx| {
                                                ent_rm.update(cx, |this, cx| {
                                                    this.mark_word_unknown(&w_rm, lang, cx);
                                                });
                                            },
                                        ),
                                    )
                                })
                                .into_any_element(),
                        );
                    }
                    out
                })
                .h(px(list_h.max(row_h)))
                .w_full(),
                app.vocab_all_scroll.clone(),
            ))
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowAction {
    RemoveManualKnown(Lang),
    RestoreManualUnknown(Lang),
    ExcludeLearned(Lang),
    RestoreExcluded(Lang),
    RemoveName(Lang),
}

impl RowAction {
    fn undo_kind(self) -> VocabUndoKind {
        match self {
            Self::RemoveManualKnown(l) => VocabUndoKind::ManualKnown(l),
            Self::RestoreManualUnknown(l) => VocabUndoKind::ManualUnknown(l),
            Self::ExcludeLearned(l) => VocabUndoKind::LearnedExclude(l),
            Self::RestoreExcluded(l) => VocabUndoKind::LearnedRestore(l),
            Self::RemoveName(l) => VocabUndoKind::Name(l),
        }
    }
}

struct VocabListRow {
    word: String,
    subtitle: Option<String>,
    badge: Option<(&'static str, gpui::Hsla, gpui::Hsla)>,
}

fn sort_vocab_rows(rows: &mut [VocabListRow], sort: VocabListSort) {
    match sort {
        VocabListSort::Recent => rows.reverse(),
        VocabListSort::Alpha => rows.sort_by(|a, b| {
            a.word
                .to_lowercase()
                .cmp(&b.word.to_lowercase())
                .then_with(|| a.word.cmp(&b.word))
        }),
    }
}

fn apply_vocab_batch_action(
    this: &mut YeduApp,
    action: RowAction,
    words: &[String],
    record_undo: bool,
    cx: &mut Context<YeduApp>,
) {
    if words.is_empty() {
        return;
    }
    let set: std::collections::HashSet<&str> = words.iter().map(String::as_str).collect();
    let mut affected: Vec<String> = Vec::new();
    match action {
        RowAction::RemoveManualKnown(lang) => {
            let target = if !lang.is_zh() {
                &mut this
                    .store
                    .known
                    .lang_words_mut(lang)
                    .expect("not Chinese")
                    .marked
            } else {
                &mut this.store.known.marked
            };
            target.retain(|x| {
                if set.contains(x.as_str()) {
                    affected.push(x.clone());
                    false
                } else {
                    true
                }
            });
            if !affected.is_empty() {
                let _ = this.store.known.save();
                this.trigger_library_recompute(cx);
            }
        }
        RowAction::RestoreManualUnknown(lang) => {
            let target = if !lang.is_zh() {
                &mut this
                    .store
                    .known
                    .lang_words_mut(lang)
                    .expect("not Chinese")
                    .unknown
            } else {
                &mut this.store.known.unknown
            };
            target.retain(|x| {
                if set.contains(x.as_str()) {
                    affected.push(x.clone());
                    false
                } else {
                    true
                }
            });
            if !affected.is_empty() {
                let _ = this.store.known.save();
                this.trigger_library_recompute(cx);
            }
        }
        RowAction::ExcludeLearned(lang) => {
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
            for w in words {
                if !target.iter().any(|x| x == w) {
                    target.push(w.clone());
                    affected.push(w.clone());
                }
            }
            if !affected.is_empty() {
                let _ = this.store.known.save();
                this.trigger_library_recompute(cx);
            }
        }
        RowAction::RestoreExcluded(lang) => {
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
            target.retain(|x| {
                if set.contains(x.as_str()) {
                    affected.push(x.clone());
                    false
                } else {
                    true
                }
            });
            if !affected.is_empty() {
                let _ = this.store.known.save();
                this.trigger_library_recompute(cx);
            }
        }
        RowAction::RemoveName(lang) => {
            if !lang.is_zh() {
                let target = &mut this
                    .store
                    .known
                    .lang_words_mut(lang)
                    .expect("not Chinese")
                    .names;
                target.retain(|x| {
                    if set.contains(x.as_str()) {
                        affected.push(x.clone());
                        false
                    } else {
                        true
                    }
                });
                if !affected.is_empty() {
                    let _ = this.store.known.save();
                }
            } else {
                let (mut cur, _) = hanstat::load_user_dict();
                cur.retain(|x| {
                    if set.contains(x.as_str()) {
                        affected.push(x.clone());
                        false
                    } else {
                        true
                    }
                });
                if !affected.is_empty() {
                    let _ = hanstat::save_user_dict(&cur);
                    invalidate_user_dict_cache();
                    for w in &affected {
                        this.user_names.remove(w);
                    }
                }
            }
            if !affected.is_empty() {
                this.auto_refresh_done_key = None;
                crate::reader_state::invalidate_word_mark_cache();
                this.trigger_library_recompute(cx);
            }
        }
    }
    for w in &affected {
        this.vocab_ui.selected.remove(w);
    }
    if record_undo && !affected.is_empty() {
        this.vocab_ui.undo = Some(VocabUndo {
            kind: action.undo_kind(),
            words: affected,
        });
    }
    cx.notify();
}

fn apply_vocab_undo(this: &mut YeduApp, cx: &mut Context<YeduApp>) {
    let Some(undo) = this.vocab_ui.undo.take() else {
        return;
    };
    if undo.words.is_empty() {
        return;
    }
    let count = undo.words.len();
    let first = undo.words[0].clone();
    match undo.kind {
        VocabUndoKind::ManualKnown(lang) => {
            let target = if !lang.is_zh() {
                &mut this
                    .store
                    .known
                    .lang_words_mut(lang)
                    .expect("not Chinese")
                    .marked
            } else {
                &mut this.store.known.marked
            };
            for w in &undo.words {
                if !target.iter().any(|x| x == w) {
                    target.push(w.clone());
                }
            }
            let _ = this.store.known.save();
            this.trigger_library_recompute(cx);
        }
        VocabUndoKind::ManualUnknown(lang) => {
            let target = if !lang.is_zh() {
                &mut this
                    .store
                    .known
                    .lang_words_mut(lang)
                    .expect("not Chinese")
                    .unknown
            } else {
                &mut this.store.known.unknown
            };
            for w in &undo.words {
                if !target.iter().any(|x| x == w) {
                    target.push(w.clone());
                }
            }
            let _ = this.store.known.save();
            this.trigger_library_recompute(cx);
        }
        VocabUndoKind::LearnedExclude(lang) => {
            let set: std::collections::HashSet<&str> =
                undo.words.iter().map(String::as_str).collect();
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
            target.retain(|x| !set.contains(x.as_str()));
            let _ = this.store.known.save();
            this.trigger_library_recompute(cx);
        }
        VocabUndoKind::LearnedRestore(lang) => {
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
            for w in &undo.words {
                if !target.iter().any(|x| x == w) {
                    target.push(w.clone());
                }
            }
            let _ = this.store.known.save();
            this.trigger_library_recompute(cx);
        }
        VocabUndoKind::Name(lang) => {
            if !lang.is_zh() {
                let target = &mut this
                    .store
                    .known
                    .lang_words_mut(lang)
                    .expect("not Chinese")
                    .names;
                for w in &undo.words {
                    if !target.iter().any(|x| x == w) {
                        target.push(w.clone());
                    }
                }
                let _ = this.store.known.save();
            } else {
                let (mut cur, _) = hanstat::load_user_dict();
                for w in &undo.words {
                    if !cur.iter().any(|x| x == w) {
                        cur.push(w.clone());
                    }
                    this.user_names.insert(w.clone());
                }
                let _ = hanstat::save_user_dict(&cur);
                invalidate_user_dict_cache();
            }
            this.auto_refresh_done_key = None;
            crate::reader_state::invalidate_word_mark_cache();
            this.trigger_library_recompute(cx);
        }
    }
    let msg = if count == 1 {
        format!("Undid change for “{first}”")
    } else {
        format!("Restored {} items", fmt_int(count as u64))
    };
    this.push_toast(msg, cx);
}

fn render_undo_banner(
    app: &YeduApp,
    expected_kind: VocabUndoKind,
    noun_plural: &'static str,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Option<Div> {
    let undo = app.vocab_ui.undo.as_ref()?;
    if undo.kind != expected_kind || undo.words.is_empty() {
        return None;
    }
    let verb = match undo.kind {
        VocabUndoKind::ManualKnown(_) | VocabUndoKind::Name(_) => "Removed",
        VocabUndoKind::ManualUnknown(_) | VocabUndoKind::LearnedRestore(_) => "Restored",
        VocabUndoKind::LearnedExclude(_) => "Excluded",
    };
    let label = if undo.words.len() == 1 {
        format!("{verb} “{}”", undo.words[0])
    } else {
        format!("{verb} {} {noun_plural}", fmt_int(undo.words.len() as u64))
    };
    Some(
        div()
            .w_full()
            .rounded(px(8.0))
            .px(px(12.0))
            .py(px(7.0))
            .bg(with_alpha(th.mauve, if th.dark { 0.14 } else { 0.10 }))
            .border_1()
            .border_color(with_alpha(th.mauve, if th.dark { 0.34 } else { 0.26 }))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(icon(Icon::Undo, 14.0, false, th.mauve_ink))
                    .child(
                        div()
                            .truncate()
                            .text_size(th.sz(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.text)
                            .child(label),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        button(
                            "vocab-undo-apply",
                            "Undo",
                            Some(Icon::Undo),
                            ButtonVariant::Secondary,
                            false,
                            th,
                        )
                        .h(th.sz(24.0))
                        .px(px(9.0))
                        .text_size(th.sz(11.5))
                        .on_click(cx.listener(|this, _, _, cx| {
                            apply_vocab_undo(this, cx);
                        })),
                    )
                    .child(
                        icon_button("vocab-undo-dismiss", Icon::Close, false, None, th)
                            .w(th.sz(24.0))
                            .h(th.sz(24.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vocab_ui.undo = None;
                                cx.notify();
                            })),
                    ),
            ),
    )
}

fn render_empty_state(
    ic: Icon,
    title: impl Into<gpui::SharedString>,
    subtitle: impl Into<gpui::SharedString>,
    cta: Option<gpui::AnyElement>,
    th: &YeduTheme,
) -> Div {
    div()
        .w_full()
        .rounded(px(9.0))
        .bg(th.mantle)
        .border_1()
        .border_color(th.hairline)
        .py(px(28.0))
        .px(px(16.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .child(
            div()
                .w(th.sz(38.0))
                .h(th.sz(38.0))
                .rounded(px(10.0))
                .bg(with_alpha(th.mauve, if th.dark { 0.14 } else { 0.10 }))
                .border_1()
                .border_color(with_alpha(th.mauve, if th.dark { 0.28 } else { 0.22 }))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(ic, 19.0, false, th.mauve_ink)),
        )
        .child(
            div()
                .text_size(th.sz(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.text)
                .child(title.into()),
        )
        .child(
            div()
                .max_w(th.sz(420.0))
                .text_center()
                .text_size(th.sz(12.0))
                .text_color(th.muted)
                .child(subtitle.into()),
        )
        .when_some(cta, |d, btn| d.child(div().pt(px(4.0)).child(btn)))
}

struct VocabListConfig {
    list_id: &'static str,
    row_prefix: &'static str,
    chk_prefix: &'static str,
    act_prefix: &'static str,
    noun_singular: &'static str,
    noun_plural: &'static str,
    action_label: &'static str,
    action_icon: Icon,
    bulk_label: &'static str,
    bulk_danger: bool,
    total_unfiltered: usize,
    filtering: bool,
    max_list_h: f32,
    action: RowAction,
}

fn render_vocab_word_list(
    app: &YeduApp,
    cfg: VocabListConfig,
    rows: Vec<VocabListRow>,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let shown_count = rows.len();
    let visible_words: Vec<String> = rows.iter().map(|r| r.word.clone()).collect();
    let selected_visible: Vec<String> = visible_words
        .iter()
        .filter(|w| app.vocab_ui.selected.contains(*w))
        .cloned()
        .collect();
    let sel_count = selected_visible.len();
    let all_selected = shown_count > 0 && sel_count == shown_count;
    let some_selected = sel_count > 0 && sel_count < shown_count;
    let sort = app.vocab_ui.sort;

    let toggle_all_words = visible_words.clone();
    let master_chk = div()
        .id((cfg.chk_prefix, usize::MAX))
        .w(th.sz(16.0))
        .h(th.sz(16.0))
        .flex_none()
        .rounded(px(4.0))
        .bg(if all_selected {
            th.mauve
        } else if some_selected {
            with_alpha(th.mauve, if th.dark { 0.25 } else { 0.18 })
        } else {
            th.surface0
        })
        .border_1()
        .border_color(if all_selected || some_selected {
            th.mauve
        } else {
            th.surface2
        })
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::PointingHand)
        .on_click(cx.listener(move |this, _, _, cx| {
            if all_selected {
                for w in &toggle_all_words {
                    this.vocab_ui.selected.remove(w);
                }
            } else {
                for w in &toggle_all_words {
                    this.vocab_ui.selected.insert(w.clone());
                }
            }
            cx.notify();
        }))
        .when(all_selected, |d| {
            d.child(icon(Icon::Confirm, 10.5, true, th.on_accent))
        })
        .when(some_selected, |d| {
            d.child(
                div()
                    .w(th.sz(8.0))
                    .h(px(2.0))
                    .rounded(px(1.0))
                    .bg(th.mauve_ink),
            )
        });

    let count_text = if sel_count > 0 {
        format!("{} selected", fmt_int(sel_count as u64))
    } else if cfg.filtering {
        format!(
            "{} of {} matching",
            fmt_int(shown_count as u64),
            fmt_int(cfg.total_unfiltered as u64)
        )
    } else {
        let noun = if shown_count == 1 {
            cfg.noun_singular
        } else {
            cfg.noun_plural
        };
        format!("{} {noun}", fmt_int(shown_count as u64))
    };

    let right_header: gpui::AnyElement = if sel_count > 0 {
        let bulk_words = selected_visible.clone();
        let bulk_action = cfg.action;
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                button(
                    (cfg.act_prefix, usize::MAX - 1),
                    format!("{} ({})", cfg.bulk_label, fmt_int(sel_count as u64)),
                    Some(cfg.action_icon),
                    if cfg.bulk_danger {
                        ButtonVariant::Danger
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(24.0))
                .px(px(9.0))
                .text_size(th.sz(11.5))
                .on_click(cx.listener(move |this, _, _, cx| {
                    apply_vocab_batch_action(this, bulk_action, &bulk_words, true, cx);
                })),
            )
            .child(
                button(
                    (cfg.act_prefix, usize::MAX),
                    "Clear",
                    None,
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .h(th.sz(24.0))
                .px(px(7.0))
                .text_size(th.sz(11.5))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vocab_ui.clear_selection();
                    cx.notify();
                })),
            )
            .into_any_element()
    } else {
        segmented_track(th)
            .child(
                segmented_item(
                    (cfg.row_prefix, usize::MAX - 1),
                    "Recent",
                    sort == VocabListSort::Recent,
                    th,
                )
                .h(th.sz(22.0))
                .px(px(8.0))
                .text_size(th.sz(11.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vocab_ui.sort = VocabListSort::Recent;
                    cx.notify();
                })),
            )
            .child(
                segmented_item(
                    (cfg.row_prefix, usize::MAX),
                    "A–Z",
                    sort == VocabListSort::Alpha,
                    th,
                )
                .h(th.sz(22.0))
                .px(px(8.0))
                .text_size(th.sz(11.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vocab_ui.sort = VocabListSort::Alpha;
                    cx.notify();
                })),
            )
            .into_any_element()
    };

    let header = div()
        .w_full()
        .px(px(12.0))
        .py(px(7.0))
        .bg(with_alpha(th.surface0, if th.dark { 0.45 } else { 0.55 }))
        .border_b_1()
        .border_color(th.hairline)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(master_chk)
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .font_weight(if sel_count > 0 {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if sel_count > 0 {
                            th.mauve_ink
                        } else {
                            th.muted
                        })
                        .child(count_text),
                ),
        )
        .child(right_header);

    let row_h = (40.0 * th.ui_scale).round();
    let list_h = ((shown_count as f32) * row_h)
        .min(cfg.max_list_h)
        .max(row_h);
    let rows_arc = std::sync::Arc::new(rows);
    let selected_arc = std::sync::Arc::new(app.vocab_ui.selected.clone());
    let th_c = *th;
    let ent = cx.entity().clone();
    let row_prefix = cfg.row_prefix;
    let chk_prefix = cfg.chk_prefix;
    let act_prefix = cfg.act_prefix;
    let action_label = cfg.action_label;
    let action_icon = cfg.action_icon;
    let row_action = cfg.action;

    let list_el = bind_nested_uniform_list_scroll(
        gpui::uniform_list(cfg.list_id, shown_count, move |range, _win, _cx| {
            let mut out = Vec::with_capacity(range.len());
            for i in range {
                let Some(row) = rows_arc.get(i) else {
                    continue;
                };
                let checked = selected_arc.contains(&row.word);
                let w_tog = row.word.clone();
                let w_act = row.word.clone();
                let ent_tog = ent.clone();
                let ent_act = ent.clone();
                let hover = th_c.hover_fill;
                let row_bg = if checked {
                    with_alpha(th_c.mauve, if th_c.dark { 0.11 } else { 0.08 })
                } else {
                    with_alpha(th_c.mantle, 0.0)
                };
                out.push(
                    div()
                        .id((row_prefix, i))
                        .w_full()
                        .h(px(row_h))
                        .px(px(12.0))
                        .bg(row_bg)
                        .when(i + 1 < shown_count, |d| {
                            d.border_b_1().border_color(with_alpha(th_c.hairline, 0.45))
                        })
                        .hover(move |s| s.bg(hover))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .id((chk_prefix, i))
                                        .w(th_c.sz(16.0))
                                        .h(th_c.sz(16.0))
                                        .flex_none()
                                        .rounded(px(4.0))
                                        .bg(if checked { th_c.mauve } else { th_c.surface0 })
                                        .border_1()
                                        .border_color(if checked {
                                            th_c.mauve
                                        } else {
                                            th_c.surface2
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .on_click(move |_, _, cx| {
                                            ent_tog.update(cx, |this, cx| {
                                                if !this.vocab_ui.selected.remove(&w_tog) {
                                                    this.vocab_ui.selected.insert(w_tog.clone());
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .when(checked, |d| {
                                            d.child(icon(Icon::Confirm, 10.5, true, th_c.on_accent))
                                        }),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(th_c.sz(14.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(th_c.text)
                                        .child(row.word.clone()),
                                )
                                .when_some(row.subtitle.clone(), |d, sub| {
                                    d.child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(th_c.sz(11.5))
                                            .text_color(th_c.muted)
                                            .child(sub),
                                    )
                                })
                                .when_some(row.badge, |d, (lbl, bg_col, ink_col)| {
                                    d.child(pill_badge(lbl, bg_col, ink_col, th_c.dark))
                                }),
                        )
                        .child(
                            button(
                                (act_prefix, i),
                                action_label,
                                Some(action_icon),
                                ButtonVariant::Ghost,
                                false,
                                &th_c,
                            )
                            .flex_none()
                            .h(th_c.sz(26.0))
                            .px(px(8.0))
                            .text_size(th_c.sz(11.5))
                            .on_click(move |_, _, cx| {
                                ent_act.update(cx, |this, cx| {
                                    apply_vocab_batch_action(
                                        this,
                                        row_action,
                                        std::slice::from_ref(&w_act),
                                        true,
                                        cx,
                                    );
                                });
                            }),
                        )
                        .into_any_element(),
                );
            }
            out
        })
        .w_full()
        .h(px(list_h)),
        app.nested_list_scroll(cfg.list_id),
    );

    div()
        .w_full()
        .rounded(px(9.0))
        .bg(th.mantle)
        .border_1()
        .border_color(th.hairline)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(header)
        .child(list_el)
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

    let active_tab = app.vocab_ui.manual_tab;
    let is_unknown_tab = active_tab == ManualSubTab::Unknown;
    let active_source = if is_unknown_tab { &unknown } else { &marked };
    let existing_set: std::collections::HashSet<&str> =
        active_source.iter().map(String::as_str).collect();

    let raw_input = app.add_word_input.read(cx).value.clone();
    let query = raw_input.trim().to_owned();
    let query_lower = query.to_lowercase();
    let query_folded =
        (lang.is_zh() && app.fold_trad_simp && !query.is_empty()).then(|| anki::fold(&query, true));
    let filtering = !query.is_empty();

    let parsed_batch = parse_batch_terms(&raw_input);
    let new_terms: Vec<String> = parsed_batch
        .iter()
        .filter(|w| !existing_set.contains(w.as_str()))
        .cloned()
        .collect();

    let mut rows: Vec<VocabListRow> = active_source
        .iter()
        .filter(|w| {
            !filtering || matches_vocab_query(w, &query, &query_lower, query_folded.as_deref())
        })
        .map(|w| VocabListRow {
            word: w.clone(),
            subtitle: None,
            badge: if is_unknown_tab {
                Some(("Marked unknown", th.red, th.red_ink))
            } else {
                None
            },
        })
        .collect();
    sort_vocab_rows(&mut rows, app.vocab_ui.sort);

    let clear_all_words = active_source.clone();
    let clear_all_action = if is_unknown_tab {
        RowAction::RestoreManualUnknown(lang)
    } else {
        RowAction::RemoveManualKnown(lang)
    };
    let undo_banner = render_undo_banner(app, clear_all_action.undo_kind(), "words", th, cx);
    let avail_content_h = modal_content_height(window, th);
    let undo_extra = if undo_banner.is_some() { 50.0 } else { 0.0 };
    let max_list_h =
        (avail_content_h - (168.0 + undo_extra) * th.ui_scale).max(200.0 * th.ui_scale);

    let (add_label, add_disabled) = if parsed_batch.is_empty() {
        (
            if is_unknown_tab {
                "Mark unknown".to_owned()
            } else {
                "Add word".to_owned()
            },
            true,
        )
    } else if new_terms.is_empty() {
        (
            if is_unknown_tab {
                "Already unknown".to_owned()
            } else {
                "Already marked".to_owned()
            },
            true,
        )
    } else if new_terms.len() == 1 {
        (
            if is_unknown_tab {
                "Mark unknown".to_owned()
            } else {
                "Add word".to_owned()
            },
            false,
        )
    } else {
        (
            if is_unknown_tab {
                format!("Mark {} unknown", new_terms.len())
            } else {
                format!("Add {} words", new_terms.len())
            },
            false,
        )
    };

    let add_terms_btn = new_terms.clone();
    let add_terms_cta = new_terms.clone();
    let sub_tabs = segmented_track(th)
        .child(
            segmented_item(
                "man-tab-known",
                format!("Marked known ({})", fmt_int(marked.len() as u64)),
                !is_unknown_tab,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.vocab_ui.manual_tab = ManualSubTab::Known;
                this.vocab_ui.clear_selection();
                this.vocab_clear_armed = false;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "man-tab-unknown",
                format!("Marked unknown ({})", fmt_int(unknown.len() as u64)),
                is_unknown_tab,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.vocab_ui.manual_tab = ManualSubTab::Unknown;
                this.vocab_ui.clear_selection();
                this.vocab_clear_armed = false;
                cx.notify();
            })),
        );

    let list_body: gpui::AnyElement = if rows.is_empty() {
        let cta = (!add_disabled).then(|| {
            let cta_label = if add_terms_cta.len() == 1 {
                if is_unknown_tab {
                    format!("Mark “{}” unknown", add_terms_cta[0])
                } else {
                    format!("Mark “{}” known", add_terms_cta[0])
                }
            } else {
                add_label.clone()
            };
            button(
                "man-empty-add",
                cta_label,
                Some(if is_unknown_tab {
                    Icon::MarkUnknown
                } else {
                    Icon::Add
                }),
                ButtonVariant::Primary,
                false,
                th,
            )
            .h(th.sz(30.0))
            .px(px(12.0))
            .on_click(cx.listener(move |this, _, win, cx| {
                if this.add_vocab_manual_words_batch(&add_terms_cta, lang, is_unknown_tab, cx) > 0 {
                    this.add_word_input.update(cx, |inp, cx| inp.clear(win, cx));
                }
            }))
            .into_any_element()
        });
        let (title, subtitle) = if filtering {
            (
                "No matching words",
                if is_unknown_tab {
                    format!("No marked-unknown words match “{query}”.")
                } else {
                    format!("No manually marked words match “{query}”.")
                },
            )
        } else if is_unknown_tab {
            (
                "No words marked unknown",
                "Words you explicitly mark unknown override curriculum levels, lists, and books read.".to_owned(),
            )
        } else {
            (
                "No manually marked words yet",
                "Mark words known while reading, or type one or more words above to add them."
                    .to_owned(),
            )
        };
        render_empty_state(
            if is_unknown_tab {
                Icon::MarkUnknown
            } else {
                Icon::Selected
            },
            title,
            subtitle,
            cta,
            th,
        )
        .into_any_element()
    } else {
        render_vocab_word_list(
            app,
            VocabListConfig {
                list_id: if is_unknown_tab {
                    "vocab-manual-unknown-list"
                } else {
                    "vocab-manual-marked-list"
                },
                row_prefix: if is_unknown_tab { "unk-row" } else { "man-row" },
                chk_prefix: if is_unknown_tab { "unk-chk" } else { "man-chk" },
                act_prefix: if is_unknown_tab { "unk-act" } else { "man-act" },
                noun_singular: "word",
                noun_plural: "words",
                action_label: if is_unknown_tab { "Restore" } else { "Remove" },
                action_icon: if is_unknown_tab {
                    Icon::Restore
                } else {
                    Icon::Remove
                },
                bulk_label: if is_unknown_tab {
                    "Restore selected"
                } else {
                    "Remove selected"
                },
                bulk_danger: !is_unknown_tab,
                total_unfiltered: active_source.len(),
                filtering,
                max_list_h,
                action: if is_unknown_tab {
                    RowAction::RestoreManualUnknown(lang)
                } else {
                    RowAction::RemoveManualKnown(lang)
                },
            },
            rows,
            th,
            cx,
        )
        .into_any_element()
    };

    card(th)
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(sub_tabs)
                .when(!active_source.is_empty(), |d| {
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
                                .h(th.sz(26.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.export_manually_marked_dialog(
                                            lang,
                                            is_unknown_tab,
                                            true,
                                            cx,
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
                                .h(th.sz(26.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.export_manually_marked_dialog(
                                            lang,
                                            is_unknown_tab,
                                            false,
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .child(
                                two_step_danger_button(
                                    "man-clear-all",
                                    if is_unknown_tab {
                                        "Restore all"
                                    } else {
                                        "Clear all"
                                    },
                                    if is_unknown_tab {
                                        "Confirm restore all?"
                                    } else {
                                        "Confirm clear all?"
                                    },
                                    Some(if is_unknown_tab {
                                        Icon::Restore
                                    } else {
                                        Icon::Delete
                                    }),
                                    app.vocab_clear_armed,
                                    th,
                                )
                                .h(th.sz(26.0))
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
                                        apply_vocab_batch_action(
                                            this,
                                            clear_all_action,
                                            &clear_all_words,
                                            true,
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
                        add_label,
                        Some(if is_unknown_tab {
                            Icon::MarkUnknown
                        } else {
                            Icon::Add
                        }),
                        ButtonVariant::Primary,
                        add_disabled,
                        th,
                    )
                    .h(th.sz(32.0))
                    .px(px(12.0))
                    .on_click(cx.listener(move |this, _, win, cx| {
                        if this.add_vocab_manual_words_batch(
                            &add_terms_btn,
                            lang,
                            is_unknown_tab,
                            cx,
                        ) > 0
                        {
                            this.add_word_input.update(cx, |inp, cx| inp.clear(win, cx));
                        }
                    })),
                ),
        )
        .children(undo_banner)
        .child(list_body)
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
    let taken_back: Vec<String> = if ko {
        app.store.known.lang_words_or_empty(lang).taken_back.clone()
    } else {
        app.store.known.taken_back.clone()
    };

    let mut books_card = card(th).p(px(16.0)).flex().flex_col().gap(px(8.0)).child(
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
        books_card = books_card.child(
            div()
                .text_size(th.sz(12.5))
                .text_color(th.subtext1)
                .child("Click ✓ beside a book in the Library once you finish reading it."),
        );
    } else {
        for (i, rb) in books.iter().rev().enumerate() {
            let rid = rb.id.clone();
            books_card = books_card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .bg(th.mantle)
                    .border_1()
                    .border_color(with_alpha(th.hairline, 0.7))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(th.sz(13.0))
                                    .font_weight(FontWeight::MEDIUM)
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

    let mut root = div().flex().flex_col().gap(px(14.0)).child(books_card);

    let learned_all = app
        .store
        .known
        .learned_reading_words(lang, app.fold_trad_simp, false);

    if learned_all.is_empty() && taken_back.is_empty() {
        return root;
    }

    let mut word_source_book: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    for rb in app.store.known.read.iter().filter(|b| b.lang() == lang) {
        for w in &rb.words {
            word_source_book
                .entry(w.clone())
                .or_insert_with(|| rb.title.clone());
        }
    }

    let active_tab = app.vocab_ui.learned_tab;
    let is_excluded_tab = active_tab == LearnedSubTab::Excluded;
    let lrn_q = app
        .vocab_learned_search_input
        .read(cx)
        .value
        .trim()
        .to_owned();
    let lrn_ql = lrn_q.to_lowercase();
    let lrn_qf =
        (lang.is_zh() && app.fold_trad_simp && !lrn_q.is_empty()).then(|| anki::fold(&lrn_q, true));
    let filtering = !lrn_q.is_empty();

    let source_words: &[String] = if is_excluded_tab {
        &taken_back
    } else {
        &learned_all
    };
    let mut rows: Vec<VocabListRow> = source_words
        .iter()
        .filter(|w| {
            !filtering
                || matches_vocab_query(w, &lrn_q, &lrn_ql, lrn_qf.as_deref())
                || word_source_book
                    .get(*w)
                    .is_some_and(|t| t.to_lowercase().contains(&lrn_ql))
        })
        .map(|w| {
            let src = word_source_book
                .get(w)
                .map(|t| format!("from {t}"))
                .unwrap_or_else(|| "Across books".to_owned());
            VocabListRow {
                word: w.clone(),
                subtitle: Some(src),
                badge: if is_excluded_tab {
                    Some(("Excluded", th.peach, th.peach_ink))
                } else {
                    None
                },
            }
        })
        .collect();
    sort_vocab_rows(&mut rows, app.vocab_ui.sort);

    let sub_tabs = segmented_track(th)
        .child(
            segmented_item(
                "lrn-tab-active",
                format!("Learned ({})", fmt_int(learned_all.len() as u64)),
                !is_excluded_tab,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.vocab_ui.learned_tab = LearnedSubTab::Learned;
                this.vocab_ui.clear_selection();
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "lrn-tab-excluded",
                format!("Excluded ({})", fmt_int(taken_back.len() as u64)),
                is_excluded_tab,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.vocab_ui.learned_tab = LearnedSubTab::Excluded;
                this.vocab_ui.clear_selection();
                cx.notify();
            })),
        );

    let row_action = if is_excluded_tab {
        RowAction::RestoreExcluded(lang)
    } else {
        RowAction::ExcludeLearned(lang)
    };
    let undo_banner = render_undo_banner(app, row_action.undo_kind(), "words", th, cx);

    let list_body: gpui::AnyElement = if rows.is_empty() {
        let (title, subtitle) = if filtering {
            (
                "No matching words",
                format!("No words or books match “{lrn_q}”."),
            )
        } else if is_excluded_tab {
            (
                "No excluded reading words",
                "Words you exclude from learned reading vocabulary appear here so you can restore them anytime.".to_owned(),
            )
        } else {
            (
                "No learned reading words",
                "All words learned from finished books are currently excluded.".to_owned(),
            )
        };
        render_empty_state(Icon::Learned, title, subtitle, None, th).into_any_element()
    } else {
        render_vocab_word_list(
            app,
            VocabListConfig {
                list_id: if is_excluded_tab {
                    "vocab-learned-excluded-list"
                } else {
                    "vocab-learned-words-list"
                },
                row_prefix: if is_excluded_tab {
                    "lrn-ex-row"
                } else {
                    "lrn-row"
                },
                chk_prefix: if is_excluded_tab {
                    "lrn-ex-chk"
                } else {
                    "lrn-chk"
                },
                act_prefix: if is_excluded_tab {
                    "lrn-ex-act"
                } else {
                    "lrn-act"
                },
                noun_singular: "word",
                noun_plural: "words",
                action_label: if is_excluded_tab {
                    "Restore"
                } else {
                    "Exclude"
                },
                action_icon: if is_excluded_tab {
                    Icon::Restore
                } else {
                    Icon::Remove
                },
                bulk_label: if is_excluded_tab {
                    "Restore selected"
                } else {
                    "Exclude selected"
                },
                bulk_danger: !is_excluded_tab,
                total_unfiltered: source_words.len(),
                filtering,
                max_list_h: 340.0 * th.ui_scale,
                action: row_action,
            },
            rows,
            th,
            cx,
        )
        .into_any_element()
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
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(sub_tabs)
                    .when(!is_excluded_tab && !learned_all.is_empty(), |d| {
                        d.child(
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
                                    .h(th.sz(26.0))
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
                                    .h(th.sz(26.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.export_learned_reading_dialog(lang, false, cx);
                                        },
                                    )),
                                ),
                        )
                    }),
            )
            .child(text_input(&app.vocab_learned_search_input, th, window, cx))
            .children(undo_banner)
            .child(list_body),
    );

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
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(kicker(
                    format!("LOOKED UP WORDS ({})", fmt_int(lookups.len() as u64)),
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
        c = c.child(render_empty_state(
            Icon::Find,
            "No looked-up words",
            "No lookup history matches the current filter.",
            None,
            th,
        ));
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
        let row_h = (42.0 * th.ui_scale).round();
        let list_h = ((total as f32) * row_h).min(420.0 * th.ui_scale);
        let th_c = *th;
        let ent = cx.entity().clone();
        let list_el = div()
            .w_full()
            .rounded(px(9.0))
            .bg(th.mantle)
            .border_1()
            .border_color(th.hairline)
            .overflow_hidden()
            .child(bind_nested_uniform_list_scroll(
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
                        let hover = th_c.hover_fill;
                        let meta_text = match (book_title.is_empty(), last_date.is_empty()) {
                            (false, false) => format!("{count}× · {book_title} · {last_date}"),
                            (false, true) => format!("{count}× · {book_title}"),
                            (true, false) => format!("{count}× · {last_date}"),
                            (true, true) => format!("{count}×"),
                        };
                        out.push(
                            div()
                                .id(("lu-row", i))
                                .w_full()
                                .h(px(row_h))
                                .px(px(12.0))
                                .when(i + 1 < total, |d| {
                                    d.border_b_1().border_color(with_alpha(th_c.hairline, 0.45))
                                })
                                .hover(move |s| s.bg(hover))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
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
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(th_c.text)
                                                .child(word.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(th_c.sz(11.5))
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
                                                        this.mark_word_unknown(&w_unmark, lang, cx);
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
                                                                format!("Marked “{w_mark}” known"),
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
                                            .on_click(
                                                move |_, _, cx| {
                                                    ent_forget.update(cx, |this, cx| {
                                                        rs::forget_lookup(&w_forget, lang);
                                                        let _ = rs::save();
                                                        this.push_toast(
                                                            format!("Forgot lookup “{w_forget}”"),
                                                            cx,
                                                        );
                                                    });
                                                },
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
            ));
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
    let existing_set: std::collections::HashSet<&str> = names.iter().map(String::as_str).collect();
    let raw_input = app.add_word_input.read(cx).value.clone();
    let query = raw_input.trim().to_owned();
    let query_lower = query.to_lowercase();
    let query_folded =
        (lang.is_zh() && app.fold_trad_simp && !query.is_empty()).then(|| anki::fold(&query, true));
    let filtering = !query.is_empty();

    let parsed_batch = parse_batch_terms(&raw_input);
    let new_terms: Vec<String> = parsed_batch
        .iter()
        .filter(|w| !existing_set.contains(w.as_str()))
        .cloned()
        .collect();

    let mut rows: Vec<VocabListRow> = names
        .iter()
        .filter(|w| {
            !filtering || matches_vocab_query(w, &query, &query_lower, query_folded.as_deref())
        })
        .map(|w| VocabListRow {
            word: w.clone(),
            subtitle: None,
            badge: None,
        })
        .collect();
    sort_vocab_rows(&mut rows, app.vocab_ui.sort);

    let names_kicker = format!("NAMES & TERMS ({})", fmt_int(names.len() as u64));
    let clear_all_names = names.clone();
    let undo_banner = render_undo_banner(app, VocabUndoKind::Name(lang), "names", th, cx);
    let avail_content_h = modal_content_height(window, th);
    let undo_extra = if undo_banner.is_some() { 50.0 } else { 0.0 };
    let max_list_h =
        (avail_content_h - (168.0 + undo_extra) * th.ui_scale).max(200.0 * th.ui_scale);

    let (add_label, add_disabled) = if parsed_batch.is_empty() {
        ("Add name".to_owned(), true)
    } else if new_terms.is_empty() {
        ("Already added".to_owned(), true)
    } else if new_terms.len() == 1 {
        ("Add name".to_owned(), false)
    } else {
        (format!("Add {} names", new_terms.len()), false)
    };

    let add_terms_btn = new_terms.clone();
    let add_terms_cta = new_terms.clone();

    let list_body: gpui::AnyElement = if rows.is_empty() {
        let cta = (!add_disabled).then(|| {
            let cta_label = if add_terms_cta.len() == 1 {
                format!("Add “{}”", add_terms_cta[0])
            } else {
                add_label.clone()
            };
            button(
                "names-empty-add",
                cta_label,
                Some(Icon::ProperName),
                ButtonVariant::Primary,
                false,
                th,
            )
            .h(th.sz(30.0))
            .px(px(12.0))
            .on_click(cx.listener(move |this, _, win, cx| {
                if this.add_vocab_names_batch(&add_terms_cta, lang, cx) > 0 {
                    this.add_word_input.update(cx, |inp, cx| inp.clear(win, cx));
                }
            }))
            .into_any_element()
        });
        let (title, subtitle) = if filtering {
            (
                "No matching names or terms",
                format!("No saved names match “{query}”. Press Enter or click below to add it."),
            )
        } else {
            (
                "No custom names or terms yet",
                "Saved character names and book terms are counted as single words and excluded from difficulty scores.".to_owned(),
            )
        };
        render_empty_state(Icon::ProperName, title, subtitle, cta, th).into_any_element()
    } else {
        render_vocab_word_list(
            app,
            VocabListConfig {
                list_id: "vocab-names-list",
                row_prefix: "name-row",
                chk_prefix: "name-chk",
                act_prefix: "name-del",
                noun_singular: "name",
                noun_plural: "names",
                action_label: "Remove",
                action_icon: Icon::Remove,
                bulk_label: "Remove selected",
                bulk_danger: true,
                total_unfiltered: names.len(),
                filtering,
                max_list_h,
                action: RowAction::RemoveName(lang),
            },
            rows,
            th,
            cx,
        )
        .into_any_element()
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
                .gap(px(8.0))
                .child(kicker(names_kicker, th.muted))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(!names.is_empty(), |d| {
                            d.child(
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
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.export_user_dict_dialog(cx);
                                    },
                                )),
                            )
                            .child(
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
                                        apply_vocab_batch_action(
                                            this,
                                            RowAction::RemoveName(lang),
                                            &clear_all_names,
                                            true,
                                            cx,
                                        );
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
                        add_label,
                        Some(Icon::ProperName),
                        ButtonVariant::Primary,
                        add_disabled,
                        th,
                    )
                    .h(th.sz(32.0))
                    .px(px(12.0))
                    .on_click(cx.listener(move |this, _, win, cx| {
                        if this.add_vocab_names_batch(&add_terms_btn, lang, cx) > 0 {
                            this.add_word_input.update(cx, |inp, cx| inp.clear(win, cx));
                        }
                    })),
                ),
        )
        .children(undo_banner)
        .child(list_body)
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
        let specs: [(&str, Option<Icon>); 5] = [
            ("Search saved words, readings, context…", Some(Icon::Find)),
            ("Book title or ID…", None),
            ("From YYYY-MM-DD", None),
            ("Through YYYY-MM-DD", None),
            ("Personal note / custom definition…", None),
        ];
        let inputs = specs.map(|(hint, leading)| {
            let parent = cx.entity().downgrade();
            cx.new(|cx| {
                crate::text_input::TextInput::new(hint, leading, cx).on_change(move |_, _, cx| {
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
    let q_val = state.inputs[0].read(cx).value.clone();
    let book_val = state.inputs[1].read(cx).value.clone();
    let from_val = state.inputs[2].read(cx).value.clone();
    let to_val = state.inputs[3].read(cx).value.clone();
    let active_extra_filters = [
        !book_val.trim().is_empty(),
        !from_val.trim().is_empty(),
        !to_val.trim().is_empty(),
    ]
    .into_iter()
    .filter(|&b| b)
    .count();
    let filters_open = app.vocab_ui.saved_filters_open || active_extra_filters > 0;
    let filtering = !q_val.trim().is_empty() || active_extra_filters > 0;

    let filter = hanstat_reading_core::saved_words::Filter {
        query: q_val,
        language: lang.tag().into(),
        book: book_val,
        from: from_val,
        to: to_val,
    };
    let mut entries: Vec<_> = state
        .entries
        .iter()
        .filter(|e| filter.matches(e))
        .cloned()
        .collect();
    let total_in_lang = state
        .entries
        .iter()
        .filter(|e| e.fields.get("language").map(String::as_str) == Some(lang.tag()))
        .count();
    if app.vocab_ui.sort == VocabListSort::Alpha {
        entries.sort_by(|a, b| {
            a.word
                .to_lowercase()
                .cmp(&b.word.to_lowercase())
                .then_with(|| a.word.cmp(&b.word))
        });
    }
    let export = entries.clone();
    let shown_words: Vec<String> = entries.iter().map(|e| e.word.clone()).collect();
    let selected_visible: Vec<String> = shown_words
        .iter()
        .filter(|w| state.selected.contains(*w))
        .cloned()
        .collect();
    let sel_count = selected_visible.len();
    let shown_count = entries.len();
    let all_selected = shown_count > 0 && sel_count == shown_count;
    let some_selected = sel_count > 0 && sel_count < shown_count;

    let filter_btn_label = if active_extra_filters > 0 {
        format!("Filters ({active_extra_filters})")
    } else {
        "Filters".to_owned()
    };

    let mut root = card(th)
        .p(px(18.0))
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
                    format!("SAVED WORDS ({})", fmt_int(total_in_lang as u64)),
                    th.muted,
                ))
                .when(!entries.is_empty(), |d| {
                    d.child(
                        button(
                            "saved-export",
                            "Export CSV",
                            Some(Icon::Export),
                            ButtonVariant::Secondary,
                            false,
                            th,
                        )
                        .h(th.sz(26.0))
                        .px(px(9.0))
                        .text_size(th.sz(11.5))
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
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(text_input(&state.inputs[0], th, window, cx)),
                )
                .child(
                    button(
                        "saved-toggle-filters",
                        filter_btn_label,
                        Some(Icon::Filter),
                        if filters_open {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        false,
                        th,
                    )
                    .h(th.sz(32.0))
                    .px(px(10.0))
                    .text_size(th.sz(12.0))
                    .on_click(cx.listener(|a, _, _, cx| {
                        a.vocab_ui.saved_filters_open = !a.vocab_ui.saved_filters_open;
                        cx.notify();
                    })),
                ),
        );

    if filters_open {
        root = root.child(
            div()
                .w_full()
                .rounded(px(8.0))
                .p(px(10.0))
                .bg(th.mantle)
                .border_1()
                .border_color(th.hairline)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().min_w_0().child(text_input(
                            &state.inputs[1],
                            th,
                            window,
                            cx,
                        )))
                        .when(active_extra_filters > 0, |d| {
                            d.child(
                                button(
                                    "saved-clear-filters",
                                    "Reset",
                                    Some(Icon::Close),
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(30.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    |a, _, win, cx| {
                                        for inp in &a.saved_manager.inputs[1..4] {
                                            inp.update(cx, |i, cx| i.clear(win, cx));
                                        }
                                        a.vocab_ui.saved_filters_open = false;
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().min_w_0().child(text_input(
                            &state.inputs[2],
                            th,
                            window,
                            cx,
                        )))
                        .child(div().flex_1().min_w_0().child(text_input(
                            &state.inputs[3],
                            th,
                            window,
                            cx,
                        ))),
                ),
        );
    }

    if let Some(error) = &state.error {
        root = root.child(
            div()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(7.0))
                .bg(with_alpha(th.red, 0.12))
                .text_size(th.sz(12.0))
                .text_color(th.red_ink)
                .child(error.clone()),
        );
    }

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
        let mut detail = div()
            .w_full()
            .rounded(px(9.0))
            .p(px(14.0))
            .bg(th.mantle)
            .border_1()
            .border_color(with_alpha(th.mauve, if th.dark { 0.35 } else { 0.28 }))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(th.sz(16.0))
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
                    )
                    .child(
                        icon_button("saved-detail-close", Icon::Close, false, None, th)
                            .w(th.sz(26.0))
                            .h(th.sz(26.0))
                            .on_click(cx.listener(|a, _, _, cx| {
                                a.saved_manager.detail = None;
                                cx.notify();
                            })),
                    ),
            );
        let ordered_keys = [
            "reading",
            "pronunciation",
            "definition",
            "sentence",
            "book",
            "saved_at",
            "custom_definition",
        ];
        let mut shown_keys = std::collections::HashSet::new();
        let mut field_pairs: Vec<(String, String)> = Vec::new();
        let mut collect_field = |k: &str, v: &str| {
            let trimmed = v.trim();
            if trimmed.is_empty() || k == "language" || k == "headword" {
                return;
            }
            let nice_key = match k {
                "saved_at" => "Saved".to_owned(),
                "custom_definition" => "Note".to_owned(),
                _ => {
                    let s = k.replace('_', " ");
                    let mut chars = s.chars();
                    match chars.next() {
                        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                        None => s,
                    }
                }
            };
            field_pairs.push((nice_key, trimmed.to_owned()));
        };
        for k in ordered_keys {
            if let Some(v) = entry.fields.get(k) {
                shown_keys.insert(k);
                collect_field(k, v);
            }
        }
        for (k, v) in &entry.fields {
            if !shown_keys.contains(k.as_str()) {
                collect_field(k, v);
            }
        }
        if !field_pairs.is_empty() {
            let mut fields_col = div().flex().flex_col().gap(px(5.0));
            for (nice_key, val) in field_pairs {
                fields_col = fields_col.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.0))
                        .child(
                            div()
                                .w(th.sz(76.0))
                                .flex_none()
                                .text_size(th.sz(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.muted)
                                .child(nice_key),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(th.sz(12.5))
                                .text_color(th.subtext1)
                                .child(val),
                        ),
                );
            }
            detail = detail.child(fields_col);
        }
        let del_word = word.clone();
        let own_cards = app.cards_go(lang) != Some(hanstat_review::make::Goes::Anki);
        detail = detail
            .child(text_input(&state.inputs[4], th, window, cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        button(
                            "saved-note",
                            "Save note",
                            Some(Icon::Confirm),
                            ButtonVariant::Primary,
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(px(10.0))
                        .text_size(th.sz(12.0))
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
                        .h(th.sz(28.0))
                        .px(px(10.0))
                        .text_size(th.sz(12.0))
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
                            "Delete",
                            Some(Icon::Delete),
                            ButtonVariant::Danger,
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(px(10.0))
                        .text_size(th.sz(12.0))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            if let Err(e) = crate::saved_words::delete_word(&del_word) {
                                a.push_toast(e, cx);
                            }
                            a.saved_manager.selected.remove(&del_word);
                            a.saved_manager.detail = None;
                            a.reload_saved_manager(cx);
                        })),
                    ),
            );
        root = root.child(detail);
    }

    let list_body: gpui::AnyElement = if entries.is_empty() {
        let (title, subtitle) = if filtering {
            (
                "No matching saved words",
                "Try clearing or broadening your search or date filters.",
            )
        } else {
            (
                "No saved words yet",
                "Tap the bookmark icon in the Reader dictionary popup to save words for study or export.",
            )
        };
        render_empty_state(Icon::SaveWord, title, subtitle, None, th).into_any_element()
    } else {
        let toggle_all = shown_words.clone();
        let master_chk = div()
            .id("saved-master-chk")
            .w(th.sz(16.0))
            .h(th.sz(16.0))
            .flex_none()
            .rounded(px(4.0))
            .bg(if all_selected {
                th.mauve
            } else if some_selected {
                with_alpha(th.mauve, if th.dark { 0.25 } else { 0.18 })
            } else {
                th.surface0
            })
            .border_1()
            .border_color(if all_selected || some_selected {
                th.mauve
            } else {
                th.surface2
            })
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .on_click(cx.listener(move |a, _, _, cx| {
                if all_selected {
                    for w in &toggle_all {
                        a.saved_manager.selected.remove(w);
                    }
                } else {
                    a.saved_manager.selected.extend(toggle_all.clone());
                }
                cx.notify();
            }))
            .when(all_selected, |d| {
                d.child(icon(Icon::Confirm, 10.5, true, th.on_accent))
            })
            .when(some_selected, |d| {
                d.child(
                    div()
                        .w(th.sz(8.0))
                        .h(px(2.0))
                        .rounded(px(1.0))
                        .bg(th.mauve_ink),
                )
            });

        let count_text = if sel_count > 0 {
            format!("{} selected", fmt_int(sel_count as u64))
        } else if filtering {
            format!(
                "{} of {} matching",
                fmt_int(shown_count as u64),
                fmt_int(total_in_lang as u64)
            )
        } else {
            format!(
                "{} {}",
                fmt_int(shown_count as u64),
                if shown_count == 1 { "word" } else { "words" }
            )
        };

        let sort = app.vocab_ui.sort;
        let right_header: gpui::AnyElement = if sel_count > 0 {
            let del_sel = selected_visible.clone();
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    button(
                        "saved-delete",
                        format!("Delete selected ({})", fmt_int(sel_count as u64)),
                        Some(Icon::Delete),
                        ButtonVariant::Danger,
                        false,
                        th,
                    )
                    .h(th.sz(24.0))
                    .px(px(9.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(move |a, _, _, cx| {
                        for word in &del_sel {
                            if let Err(e) = crate::saved_words::delete_word(word) {
                                a.push_toast(e, cx);
                            }
                            a.saved_manager.selected.remove(word);
                        }
                        if a.saved_manager
                            .detail
                            .as_ref()
                            .is_some_and(|d| del_sel.contains(d))
                        {
                            a.saved_manager.detail = None;
                        }
                        a.reload_saved_manager(cx);
                    })),
                )
                .child(
                    button(
                        "saved-clear",
                        "Clear",
                        None,
                        ButtonVariant::Ghost,
                        false,
                        th,
                    )
                    .h(th.sz(24.0))
                    .px(px(7.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(|a, _, _, cx| {
                        a.saved_manager.selected.clear();
                        cx.notify();
                    })),
                )
                .into_any_element()
        } else {
            segmented_track(th)
                .child(
                    segmented_item(
                        "saved-sort-recent",
                        "Recent",
                        sort == VocabListSort::Recent,
                        th,
                    )
                    .h(th.sz(22.0))
                    .px(px(8.0))
                    .text_size(th.sz(11.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vocab_ui.sort = VocabListSort::Recent;
                        cx.notify();
                    })),
                )
                .child(
                    segmented_item("saved-sort-alpha", "A–Z", sort == VocabListSort::Alpha, th)
                        .h(th.sz(22.0))
                        .px(px(8.0))
                        .text_size(th.sz(11.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vocab_ui.sort = VocabListSort::Alpha;
                            cx.notify();
                        })),
                )
                .into_any_element()
        };

        let header = div()
            .w_full()
            .px(px(12.0))
            .py(px(7.0))
            .bg(with_alpha(th.surface0, if th.dark { 0.45 } else { 0.55 }))
            .border_b_1()
            .border_color(th.hairline)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(master_chk)
                    .child(
                        div()
                            .text_size(th.sz(11.5))
                            .font_weight(if sel_count > 0 {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if sel_count > 0 {
                                th.mauve_ink
                            } else {
                                th.muted
                            })
                            .child(count_text),
                    ),
            )
            .child(right_header);

        let entries_arc = std::sync::Arc::new(entries);
        let selected_arc = std::sync::Arc::new(state.selected.clone());
        let open_detail = state.detail.clone();
        let th_c = *th;
        let ent = cx.entity().clone();
        let row_h = (42.0 * th.ui_scale).round();
        let avail_h = modal_content_height(window, th);
        let max_h = if open_detail.is_some() {
            (avail_h * 0.42).clamp(180.0 * th.ui_scale, 280.0 * th.ui_scale)
        } else {
            (avail_h - 168.0 * th.ui_scale).max(240.0 * th.ui_scale)
        };
        let list_h = ((shown_count as f32) * row_h).min(max_h).max(row_h);

        let list_el = bind_nested_uniform_list_scroll(
            gpui::uniform_list(
                "vocab-saved-words-list",
                shown_count,
                move |range, _win, _cx| {
                    let mut out = Vec::with_capacity(range.len());
                    for i in range {
                        let Some(entry) = entries_arc.get(i) else {
                            continue;
                        };
                        let word = entry.word.clone();
                        let word_chk = word.clone();
                        let word_open = word.clone();
                        let note = entry
                            .fields
                            .get("custom_definition")
                            .cloned()
                            .unwrap_or_default();
                        let checked = selected_arc.contains(&word);
                        let is_open = open_detail.as_deref() == Some(word.as_str());
                        let reading = entry
                            .fields
                            .get("reading")
                            .or_else(|| entry.fields.get("pronunciation"))
                            .map(|s| s.trim())
                            .filter(|s| !s.is_empty());
                        let book = entry
                            .fields
                            .get("book")
                            .map(|s| s.trim())
                            .filter(|s| !s.is_empty());
                        let date = entry
                            .fields
                            .get("saved_at")
                            .map(|s| s.trim())
                            .filter(|s| s.len() >= 10)
                            .map(|s| &s[..10]);
                        let mut meta_parts: Vec<&str> = Vec::new();
                        if let Some(r) = reading {
                            meta_parts.push(r);
                        }
                        if let Some(b) = book {
                            meta_parts.push(b);
                        }
                        if let Some(d) = date {
                            meta_parts.push(d);
                        }
                        let meta = meta_parts.join(" · ");
                        let ent_chk = ent.clone();
                        let ent_open = ent.clone();
                        let hover = th_c.hover_fill;
                        let row_bg = if is_open {
                            with_alpha(th_c.mauve, if th_c.dark { 0.16 } else { 0.11 })
                        } else if checked {
                            with_alpha(th_c.mauve, if th_c.dark { 0.10 } else { 0.07 })
                        } else {
                            with_alpha(th_c.mantle, 0.0)
                        };
                        out.push(
                            div()
                                .id(("saved-row", i))
                                .w_full()
                                .h(px(row_h))
                                .px(px(12.0))
                                .bg(row_bg)
                                .when(i + 1 < shown_count, |d| {
                                    d.border_b_1().border_color(with_alpha(th_c.hairline, 0.45))
                                })
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.bg(hover))
                                .on_click(move |_, _, cx| {
                                    ent_open.update(cx, |a, cx| {
                                        if a.saved_manager.detail.as_deref()
                                            == Some(word_open.as_str())
                                        {
                                            a.saved_manager.detail = None;
                                        } else {
                                            a.saved_manager.detail = Some(word_open.clone());
                                            a.saved_manager.inputs[4].update(cx, |inp, cx| {
                                                inp.set_value(note.clone());
                                                cx.notify();
                                            });
                                        }
                                        cx.notify();
                                    });
                                })
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .id(("saved-chk", i))
                                                .w(th_c.sz(16.0))
                                                .h(th_c.sz(16.0))
                                                .flex_none()
                                                .rounded(px(4.0))
                                                .bg(if checked {
                                                    th_c.mauve
                                                } else {
                                                    th_c.surface0
                                                })
                                                .border_1()
                                                .border_color(if checked {
                                                    th_c.mauve
                                                } else {
                                                    th_c.surface2
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    ent_chk.update(cx, |a, cx| {
                                                        if !a
                                                            .saved_manager
                                                            .selected
                                                            .remove(&word_chk)
                                                        {
                                                            a.saved_manager
                                                                .selected
                                                                .insert(word_chk.clone());
                                                        }
                                                        cx.notify();
                                                    });
                                                })
                                                .when(checked, |d| {
                                                    d.child(icon(
                                                        Icon::Confirm,
                                                        10.5,
                                                        true,
                                                        th_c.on_accent,
                                                    ))
                                                }),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(th_c.sz(14.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if is_open {
                                                    th_c.mauve_ink
                                                } else {
                                                    th_c.text
                                                })
                                                .child(word),
                                        )
                                        .when(!meta.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(th_c.sz(11.5))
                                                    .text_color(th_c.muted)
                                                    .child(meta),
                                            )
                                        }),
                                )
                                .child(icon(
                                    if is_open { Icon::Collapse } else { Icon::Next },
                                    12.0,
                                    false,
                                    if is_open { th_c.mauve_ink } else { th_c.muted },
                                ))
                                .into_any_element(),
                        );
                    }
                    out
                },
            )
            .w_full()
            .h(px(list_h)),
            app.nested_list_scroll("vocab-saved-words-list"),
        );

        div()
            .w_full()
            .rounded(px(9.0))
            .bg(th.mantle)
            .border_1()
            .border_color(th.hairline)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .child(list_el)
            .into_any_element()
    };

    root.child(list_body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_batch_terms_splits_separators_and_deduplicates() {
        assert!(parse_batch_terms("  , 、 ;\n\t ").is_empty());
        assert_eq!(
            parse_batch_terms("蒋丞, 顾飞、许行之，蒋丞\n潘智；赵柯\t顾飞"),
            vec!["蒋丞", "顾飞", "许行之", "潘智", "赵柯"]
        );
    }

    #[test]
    fn sort_vocab_rows_orders_recent_and_alpha() {
        let make = || {
            ["beta", "Alpha", "gamma"]
                .into_iter()
                .map(|w| VocabListRow {
                    word: w.to_owned(),
                    subtitle: None,
                    badge: None,
                })
                .collect::<Vec<_>>()
        };

        let mut recent = make();
        sort_vocab_rows(&mut recent, VocabListSort::Recent);
        assert_eq!(
            recent.iter().map(|r| r.word.as_str()).collect::<Vec<_>>(),
            vec!["gamma", "Alpha", "beta"]
        );

        let mut alpha = make();
        sort_vocab_rows(&mut alpha, VocabListSort::Alpha);
        assert_eq!(
            alpha.iter().map(|r| r.word.as_str()).collect::<Vec<_>>(),
            vec!["Alpha", "beta", "gamma"]
        );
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
