//! Complete 9-page Vocabulary Manager modal with full Chinese & Korean mode:
//! 1. Overview (5-source totals + Books Read unmark chips)
//! 2. Anki (Enable toggle, detected profiles, Browse collection.anki2, Reload,
//!    Decks checklist, Note Types & Fields checklist, Suspended & FSRS stability,
//!    live AnkiConnect test)
//! 3. Vocabulary levels (HSK 3.0 2025, HSK 3.0 2021, HSK 2.0 2012, TOCFL 2024 +
//!    Korean NIKL 1–6, each with word counts & "All up to" quick-select)
//! 4. Imported lists (multi-file import via canonical parser + Remove per list)
//! 5. Manually marked (full scrollable list, Quick Add input, Clear all, AND
//!    Marked Unknown section with restore chips)
//! 6. Learned from reading (books marked read with unmark + words learned +
//!    Taken-back / excluded words restore)
//! 7. Looked up (full list, min-count filter, hide-known toggle, + Known, Forget)
//! 8. Names & terms (Quick Add input, Export dictionary, Remove all, full list)
//! 9. Matching rules (Match Traditional ↔ Simplified always reachable)

use crate::app::{VocabPage, YeduApp};
use crate::components::{
    ButtonVariant, bind_nested_uniform_list_scroll, button, card, kicker, pill_badge,
    segmented_item, segmented_track, text_input, toggle_switch,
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

/// The graded words of `lang` (not Chinese, which has several systems):
/// Korean NIKL levels, JLPT (level 1 = N5).
fn level_words(lang: Lang) -> Box<dyn Iterator<Item = (u8, &'static str)>> {
    match lang {
        Lang::Ko => Box::new(korean::curriculum_words()),
        Lang::Ja => Box::new(japanese::curriculum_words()),
        Lang::En | Lang::De | Lang::Fr => {
            if let Some(curr) = hanstat_reading_core::vocab::Curriculum::for_european(lang) {
                Box::new(hanstat_reading_core::vocab::entries(curr).iter().copied())
            } else {
                Box::new(std::iter::empty())
            }
        }
        Lang::Zh => Box::new(std::iter::empty()),
    }
}

fn level_list(lang: Lang) -> &'static [u8] {
    match lang {
        Lang::Ko => &korean::LEVELS,
        Lang::Ja => &japanese::LEVELS,
        Lang::En | Lang::De | Lang::Fr => &[1, 2, 3, 4, 5, 6],
        Lang::Zh => &[],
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
        Lang::En | Lang::De | Lang::Fr => {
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
    let pages: &[(VocabPage, &'static str)] = &[
        (VocabPage::Overview, "Known words"),
        (VocabPage::Anki, "Anki"),
        (VocabPage::Levels, "Vocabulary levels"),
        (VocabPage::Lists, "Imported lists"),
        (VocabPage::Manual, "Manually marked"),
        (VocabPage::Learned, "Learned from reading"),
        (VocabPage::LookedUp, "Looked up"),
        (VocabPage::Names, "Names & terms"),
        (VocabPage::Matching, "Matching rules"),
    ];

    let page_title = pages
        .iter()
        .find(|&&(p, _)| p == app.vocab_page)
        .map(|&(_, label)| label)
        .unwrap_or("Vocabulary");

    let mut rail = div()
        .id("vocab-rail-scroll")
        .w(th.sz(224.0))
        .flex_none()
        .h_full()
        .overflow_y_scroll()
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
        .child(
            div()
                .pb(px(10.0))
                .child(
                    segmented_track(th)
                        .w_full()
                        .children(Lang::ALL.iter().map(|&l| {
                            segmented_item(
                                gpui::SharedString::from(format!("voc-lang-{}", l.tag())),
                                l.spec().native,
                                l == lang,
                                th,
                            )
                            .flex_1()
                            .justify_center()
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.vocab_lang = l;
                                    cx.notify();
                                },
                            ))
                        })),
                ),
        );

    for &(page, label) in pages {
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
                .overflow_hidden()
                .h(th.sz(32.0))
                .px(th.sz(10.0))
                .rounded(px(8.0))
                .bg(bg)
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !active { s.bg(hover) } else { s })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.vocab_page = page;
                    cx.notify();
                }))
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

    let content: Div = match app.vocab_page {
        VocabPage::Overview => render_overview(app, lang, th, cx),
        VocabPage::Anki => render_anki(app, th, window, cx),
        VocabPage::Levels => render_levels(app, lang, th, cx),
        VocabPage::Lists => render_lists(app, lang, th, cx),
        VocabPage::Manual => render_manual(app, lang, th, window, cx),
        VocabPage::Learned => render_learned(app, lang, th, cx),
        VocabPage::LookedUp => render_looked_up(app, lang, th, cx),
        VocabPage::Names => render_names(app, lang, th, window, cx),
        VocabPage::Matching => render_matching(app, th, cx),
    };

    div()
        .w(th.sz(920.0))
        .max_w_full()
        .h(th.sz(640.0))
        .max_h_full()
        .rounded(px(14.0))
        .overflow_hidden()
        .bg(th.base)
        .border_1()
        .border_color(th.popover_border)
        .shadow(th.popover_shadow())
        .flex()
        .child(rail)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .h(th.sz(46.0))
                        .px(px(20.0))
                        .border_b_1()
                        .border_color(th.hairline)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(th.sz(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child(page_title),
                                )
                                .child(pill_badge(
                                    lang.name(),
                                    match lang {
                                        Lang::Zh => th.mauve,
                                        Lang::Ko => th.teal,
                                        Lang::Ja => th.peach,
                                        Lang::En => th.blue,
                                        Lang::De => th.yellow,
                                        Lang::Fr => th.green,
                                    },
                                    match lang {
                                        Lang::Zh => th.mauve_ink,
                                        Lang::Ko => th.teal_ink,
                                        Lang::Ja => th.peach_ink,
                                        Lang::En => th.blue_ink,
                                        Lang::De => th.yellow_ink,
                                        Lang::Fr => th.green_ink,
                                    },
                                    th.dark,
                                )),
                        )
                        .child(
                            div()
                                .id("vocab-close-x")
                                .w(th.sz(28.0))
                                .h(th.sz(28.0))
                                .rounded(px(7.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .hover(|s| s.bg(th.hover_fill))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_modal = None;
                                    cx.notify();
                                }))
                                .child(icon(Icon::X, 15.0, false, th.subtext1)),
                        ),
                )
                .child(
                    div()
                        .id("vocab-content-scroll")
                        .flex_1()
                        .w_full()
                        .min_w_0()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(px(22.0))
                        .child(content.w_full().min_w_0()),
                ),
        )
}

fn render_overview(app: &YeduApp, lang: Lang, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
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
        let lst: usize = app.store.known.lists.iter().map(|l| l.words.len()).sum();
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
    let read_words: usize = read_books.iter().map(|r| r.words.len()).sum();
    let combined = if ko {
        level_words + list_words + marked_words + read_words
    } else {
        app.store.known_words_total
    };

    let mut tiles = div().flex().flex_wrap().gap(px(10.0));
    for (lbl, val, accent) in [
        (
            "Vocabulary levels",
            fmt_int(level_words as u64),
            th.blue_ink,
        ),
        ("Imported lists", fmt_int(list_words as u64), th.teal_ink),
        (
            "Manually marked",
            fmt_int(marked_words as u64),
            th.mauve_ink,
        ),
        (
            "Books marked read",
            format!(
                "{} ({} books)",
                fmt_int(read_words as u64),
                read_books.len()
            ),
            th.green_ink,
        ),
    ] {
        tiles = tiles.child(
            div()
                .flex_1()
                .min_w(th.sz(145.0))
                .p(px(12.0))
                .rounded(px(9.0))
                .bg(th.mantle)
                .border_1()
                .border_color(th.hairline)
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

    let mut read_chips = div().flex().flex_wrap().gap(px(6.0));
    for (i, rb) in read_books.iter().enumerate() {
        let rid = rb.id.clone();
        let rtitle = rb.title.clone();
        read_chips = read_chips.child(
            div()
                .id(("ov-rb", i))
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(8.0))
                .bg(th.mantle)
                .border_1()
                .border_color(th.hairline)
                .text_size(th.sz(12.5))
                .text_color(th.text)
                .child(format!("{} ({})", rtitle, fmt_int(rb.words.len() as u64)))
                .child(
                    div()
                        .id(("ov-rb-del", i))
                        .cursor(CursorStyle::PointingHand)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.unmark_book_read(&rid);
                            this.trigger_library_recompute(cx);
                        }))
                        .child(icon(Icon::X, 11.0, false, th.muted)),
                ),
        );
    }

    let mut col = div().flex().flex_col().gap(px(16.0)).child(
        card(th)
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(kicker(
                if ko {
                    "COMBINED KOREAN KNOWN VOCABULARY"
                } else {
                    "COMBINED CHINESE KNOWN VOCABULARY"
                },
                th.muted,
            ))
            .child(
                div()
                    .text_size(th.sz(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.mauve_ink)
                    .child(format!("{} words", fmt_int(combined as u64))),
            )
            .child(tiles),
    );

    if !read_books.is_empty() {
        col = col.child(
            card(th)
                .p(px(18.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("BOOKS MARKED READ (CLICK × TO UNMARK)", th.muted))
                .child(read_chips),
        );
    }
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

fn render_anki(app: &YeduApp, th: &YeduTheme, window: &Window, cx: &mut Context<YeduApp>) -> Div {
    let (anki_s, profiles) = cached_anki_settings_and_profiles();
    let path_el = app.anki_path_input.update(cx, |inp, cx| {
        inp.render_with_theme(th, window, cx).into_any_element()
    });

    let mut profile_row = div().flex().flex_wrap().gap(px(6.0));
    for (i, prof) in profiles.iter().enumerate() {
        let selected = anki_s.collection.as_deref() == Some(prof.collection.as_path());
        let p_path = prof.collection.clone();
        profile_row = profile_row.child(
            button(
                ("anki-prof", i),
                prof.name.clone(),
                None,
                if selected {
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
                this.set_anki_collection_path(&p_path.to_string_lossy(), cx);
            })),
        );
    }

    let mut root = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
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
                        .child(kicker("ANKI COLLECTION", th.muted))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(th.sz(12.5))
                                        .text_color(th.subtext1)
                                        .child("Count Anki words"),
                                )
                                .child(
                                    toggle_switch("anki-en-tog", anki_s.enabled, th).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            let (mut s, _) = anki::Settings::load();
                                            s.enabled = !s.enabled;
                                            let enabled = s.enabled;
                                            let _ = s.save();
                                            invalidate_anki_view_cache();
                                            if enabled {
                                                this.reload_anki_info(cx);
                                            } else {
                                                this.trigger_library_recompute(cx);
                                            }
                                        }),
                                    ),
                                ),
                        ),
                )
                .when(!profiles.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(th.muted)
                                    .child("Detected Anki profiles"),
                            )
                            .child(profile_row),
                    )
                })
                .when(profiles.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(th.sz(12.0))
                            .text_color(th.muted)
                            .child("No Anki profile detected in the default folder. Anki is optional — or paste/browse your custom collection.anki2 path below."),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().min_w_0().child(path_el))
                        .child(
                            button(
                                "btn-anki-apply-path",
                                "Apply",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(32.0))
                            .px(px(10.0))
                            .text_size(th.sz(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let val = this.anki_path_input.read(cx).value.clone();
                                this.set_anki_collection_path(&val, cx);
                            })),
                        )
                        .when(anki_s.collection.is_some(), |d| {
                            d.child(
                                button(
                                    "btn-anki-clear-path",
                                    "Clear",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(32.0))
                                .px(px(9.0))
                                .text_size(th.sz(12.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_anki_collection_path(cx);
                                })),
                            )
                        }),
                )
                .when_some(app.anki_error.clone(), |d, err| {
                    d.child(
                        div()
                            .text_size(th.sz(12.0))
                            .text_color(th.red_ink)
                            .child(format!("Could not open collection: {err}")),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            button(
                                "btn-anki-browse",
                                "Browse collection.anki2…",
                                Some(Icon::FolderOpen),
                                ButtonVariant::Primary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(px(10.0))
                            .text_size(th.sz(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.browse_anki_collection(cx);
                            })),
                        )
                        .child(
                            button(
                                "btn-anki-reload",
                                "Reload",
                                Some(Icon::ArrowClockwise),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(px(10.0))
                            .text_size(th.sz(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reload_anki_info(cx);
                                this.push_toast("Anki collection reloaded", cx);
                            })),
                        )
                        .child(
                            button(
                                "btn-test-ankiconnect",
                                "Test AnkiConnect",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(px(10.0))
                            .text_size(th.sz(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.test_anki_connect(cx);
                            })),
                        )
                        .when_some(app.anki_connect_status.clone(), |d, st| {
                            d.child(div().text_size(th.sz(12.0)).text_color(th.subtext1).child(st))
                        }),
                ),
        )
        .child(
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
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(th.sz(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(th.text)
                                        .child("Include suspended cards"),
                                )
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.muted)
                                        .child("Count suspended cards by their interval instead of ignoring them"),
                                ),
                        )
                        .child(
                            toggle_switch("anki-susp", anki_s.include_suspended, th).on_click(
                                cx.listener(|this, _, _, cx| {
                                    let (mut s, _) = anki::Settings::load();
                                    s.include_suspended = !s.include_suspended;
                                    let _ = s.save();
                invalidate_anki_view_cache();
                                    this.trigger_library_recompute(cx);
                                }),
                            ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(with_alpha(th.hairline, 0.5))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(th.sz(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(th.text)
                                        .child("Judge maturity by FSRS stability"),
                                )
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.muted)
                                        .child(format!(
                                            "Threshold: {} days stability (instead of 21-day interval)",
                                            anki_s.mature_stability_days
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .when(anki_s.mature_by_stability, |row| {
                                    let days = anki_s.mature_stability_days;
                                    row.child(
                                        segmented_track(th)
                                            .child(
                                                segmented_item("fsrs-14", "14d", days == 14, th)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        let (mut s, _) = anki::Settings::load();
                                                        s.mature_stability_days = 14;
                                                        let _ = s.save();
                invalidate_anki_view_cache();
                                                        this.trigger_library_recompute(cx);
                                                    })),
                                            )
                                            .child(
                                                segmented_item("fsrs-21", "21d", days == 21, th)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        let (mut s, _) = anki::Settings::load();
                                                        s.mature_stability_days = 21;
                                                        let _ = s.save();
                invalidate_anki_view_cache();
                                                        this.trigger_library_recompute(cx);
                                                    })),
                                            )
                                            .child(
                                                segmented_item("fsrs-30", "30d", days == 30, th)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        let (mut s, _) = anki::Settings::load();
                                                        s.mature_stability_days = 30;
                                                        let _ = s.save();
                invalidate_anki_view_cache();
                                                        this.trigger_library_recompute(cx);
                                                    })),
                                            )
                                            .child(
                                                segmented_item("fsrs-60", "60d", days == 60, th)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        let (mut s, _) = anki::Settings::load();
                                                        s.mature_stability_days = 60;
                                                        let _ = s.save();
                invalidate_anki_view_cache();
                                                        this.trigger_library_recompute(cx);
                                                    })),
                                            ),
                                    )
                                })
                                .child(
                                    toggle_switch("anki-fsrs", anki_s.mature_by_stability, th)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let (mut s, _) = anki::Settings::load();
                                            s.mature_by_stability = !s.mature_by_stability;
                                            let _ = s.save();
                invalidate_anki_view_cache();
                                            this.trigger_library_recompute(cx);
                                        })),
                                ),
                        ),
                ),
        );

    if let Some(info) = &app.anki_info {
        let mut deck_chips = div().flex().flex_wrap().gap(px(6.0));
        for (i, d) in info.decks.iter().enumerate() {
            let on = anki_s.deck_selected(d);
            let d_clone = d.clone();
            deck_chips = deck_chips.child(
                button(
                    ("anki-deck", i),
                    d.name.clone(),
                    if on { Some(Icon::Check) } else { None },
                    if on {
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
                .on_click(cx.listener(move |this, _, _, cx| {
                    let (mut s, _) = anki::Settings::load();
                    let cur = s.deck_selected(&d_clone);
                    s.set_deck(&d_clone, !cur);
                    let _ = s.save();
                    invalidate_anki_view_cache();
                    this.trigger_library_recompute(cx);
                })),
            );
        }

        let mut nt_col = div().flex().flex_col().gap(px(8.0));
        for (ni, nt) in info.note_types.iter().enumerate() {
            let mut f_chips = div().flex().flex_wrap().gap(px(5.0));
            for (fi, field) in nt.fields.iter().enumerate() {
                let on = anki_s.field_selected(nt, field);
                let nt_clone = nt.clone();
                let f_clone = field.clone();
                f_chips = f_chips.child(
                    button(
                        ("anki-ntf", ni * 100 + fi),
                        field.clone(),
                        if on { Some(Icon::Check) } else { None },
                        if on {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        false,
                        th,
                    )
                    .h(th.sz(24.0))
                    .px(px(8.0))
                    .text_size(th.sz(11.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let (mut s, _) = anki::Settings::load();
                        let cur = s.field_selected(&nt_clone, &f_clone);
                        s.set_field(&nt_clone, &f_clone, !cur);
                        let _ = s.save();
                        invalidate_anki_view_cache();
                        this.trigger_library_recompute(cx);
                    })),
                );
            }
            nt_col = nt_col.child(
                div()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(th.mantle)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(th.sz(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.text)
                            .child(nt.name.clone()),
                    )
                    .child(f_chips),
            );
        }

        root = root
            .child(
                card(th)
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(kicker(format!("DECKS ({})", info.decks.len()), th.muted))
                    .child(deck_chips),
            )
            .child(
                card(th)
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(kicker(
                        format!("NOTE TYPES & WORD FIELDS ({})", info.note_types.len()),
                        th.muted,
                    ))
                    .child(nt_col),
            );
    }

    root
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

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(kicker("HSK 3.0 (2025 SYLLABUS)", th.subtext1))
                .child(hsk30)
                .child(hsk30_upto),
        )
        .child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(kicker("HSK 3.0 (2021 STANDARD)", th.subtext1))
                .child(hsk2021),
        )
        .child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(kicker("HSK 2.0 (2012)", th.subtext1))
                .child(hsk20),
        )
        .child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(kicker("TOCFL (2024 TRADITIONAL)", th.subtext1))
                .child(tocfl),
        )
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
                    Some(Icon::Download),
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
            let name_rm = list.name.clone();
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
                            .child(
                                div()
                                    .text_size(th.sz(13.0))
                                    .text_color(th.text)
                                    .child(list.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(th.sz(12.0))
                                    .text_color(th.muted)
                                    .child(format!("{} words", fmt_int(list.words.len() as u64))),
                            ),
                    )
                    .child(
                        button(
                            ("rm-wlist", i),
                            "Remove",
                            Some(Icon::X),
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
    let chips_per_row: usize = if th.ui_scale >= 1.3 {
        3
    } else if th.ui_scale >= 1.12 {
        4
    } else {
        5
    };
    let chip_row_h = (36.0 * th.ui_scale).round();

    let chips: gpui::AnyElement = if marked.len() > 25 {
        let row_count = marked.len().div_ceil(chips_per_row);
        let list_h = ((row_count as f32) * chip_row_h).min(260.0 * th.ui_scale);
        let marked_arc = std::sync::Arc::new(marked.clone());
        let th_c = *th;
        let ent = cx.entity().clone();
        bind_nested_uniform_list_scroll(
            gpui::uniform_list(
                "vocab-manual-marked-list",
                row_count,
                move |range, _win, _cx| {
                    let mut out = Vec::with_capacity(range.len());
                    for r in range {
                        let start = r * chips_per_row;
                        let end = (start + chips_per_row).min(marked_arc.len());
                        let mut row_el = div()
                            .w_full()
                            .overflow_hidden()
                            .pb(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0));
                        for (offset, w) in marked_arc[start..end].iter().enumerate() {
                            let i = start + offset;
                            let w_del = w.clone();
                            let ent_c = ent.clone();
                            row_el = row_el.child(
                                div()
                                    .id(("man-word", i))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .px(px(9.0))
                                    .py(px(4.0))
                                    .rounded(px(7.0))
                                    .bg(th_c.mantle)
                                    .border_1()
                                    .border_color(th_c.hairline)
                                    .text_size(th_c.sz(13.0))
                                    .text_color(th_c.text)
                                    .child(w.clone())
                                    .child(
                                        div()
                                            .id(("man-del", i))
                                            .cursor(CursorStyle::PointingHand)
                                            .on_click(move |_, _, cx| {
                                                ent_c.update(cx, |this, cx| {
                                                    if ko {
                                                        this.store
                                                            .known
                                                            .lang_words_mut(lang)
                                                            .expect("not Chinese")
                                                            .marked
                                                            .retain(|x| x != &w_del);
                                                    } else {
                                                        this.store
                                                            .known
                                                            .marked
                                                            .retain(|x| x != &w_del);
                                                    }
                                                    let _ = this.store.known.save();
                                                    this.trigger_library_recompute(cx);
                                                });
                                            })
                                            .child(icon(Icon::X, 11.0, false, th_c.muted)),
                                    ),
                            );
                        }
                        out.push(row_el.into_any_element());
                    }
                    out
                },
            )
            .w_full()
            .h(px(list_h)),
            app.nested_list_scroll("vocab-manual-marked-list"),
        )
        .into_any_element()
    } else {
        let mut chips = div().flex().flex_wrap().gap(px(6.0));
        for (i, w) in marked.iter().enumerate() {
            let w_del = w.clone();
            chips = chips.child(
                div()
                    .id(("man-word", i))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded(px(7.0))
                    .bg(th.mantle)
                    .border_1()
                    .border_color(th.hairline)
                    .text_size(th.sz(13.0))
                    .text_color(th.text)
                    .child(w.clone())
                    .child(
                        div()
                            .id(("man-del", i))
                            .cursor(CursorStyle::PointingHand)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if ko {
                                    this.store
                                        .known
                                        .lang_words_mut(lang)
                                        .expect("not Chinese")
                                        .marked
                                        .retain(|x| x != &w_del);
                                } else {
                                    this.store.known.marked.retain(|x| x != &w_del);
                                }
                                let _ = this.store.known.save();
                                this.trigger_library_recompute(cx);
                            }))
                            .child(icon(Icon::X, 11.0, false, th.muted)),
                    ),
            );
        }
        chips.into_any_element()
    };

    let unk_chips: gpui::AnyElement = if unknown.len() > 25 {
        let row_count = unknown.len().div_ceil(chips_per_row);
        let list_h = ((row_count as f32) * chip_row_h).min(220.0 * th.ui_scale);
        let unk_arc = std::sync::Arc::new(unknown.clone());
        let th_c = *th;
        let ent = cx.entity().clone();
        bind_nested_uniform_list_scroll(
            gpui::uniform_list(
                "vocab-manual-unknown-list",
                row_count,
                move |range, _win, _cx| {
                    let mut out = Vec::with_capacity(range.len());
                    for r in range {
                        let start = r * chips_per_row;
                        let end = (start + chips_per_row).min(unk_arc.len());
                        let mut row_el = div()
                            .w_full()
                            .overflow_hidden()
                            .pb(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0));
                        for (offset, w) in unk_arc[start..end].iter().enumerate() {
                            let i = start + offset;
                            let w_del = w.clone();
                            let ent_c = ent.clone();
                            row_el = row_el.child(
                                div()
                                    .id(("unk-word", i))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .px(px(9.0))
                                    .py(px(4.0))
                                    .rounded(px(7.0))
                                    .bg(with_alpha(th_c.red, 0.12))
                                    .border_1()
                                    .border_color(with_alpha(th_c.red, 0.35))
                                    .text_size(th_c.sz(13.0))
                                    .text_color(th_c.red_ink)
                                    .child(w.clone())
                                    .child(
                                        div()
                                            .id(("unk-del", i))
                                            .cursor(CursorStyle::PointingHand)
                                            .on_click(move |_, _, cx| {
                                                ent_c.update(cx, |this, cx| {
                                                    if ko {
                                                        this.store
                                                            .known
                                                            .lang_words_mut(lang)
                                                            .expect("not Chinese")
                                                            .unknown
                                                            .retain(|x| x != &w_del);
                                                    } else {
                                                        this.store
                                                            .known
                                                            .unknown
                                                            .retain(|x| x != &w_del);
                                                    }
                                                    let _ = this.store.known.save();
                                                    this.trigger_library_recompute(cx);
                                                });
                                            })
                                            .child(icon(Icon::X, 11.0, false, th_c.red_ink)),
                                    ),
                            );
                        }
                        out.push(row_el.into_any_element());
                    }
                    out
                },
            )
            .w_full()
            .h(px(list_h)),
            app.nested_list_scroll("vocab-manual-unknown-list"),
        )
        .into_any_element()
    } else {
        let mut unk_chips = div().flex().flex_wrap().gap(px(6.0));
        for (i, w) in unknown.iter().enumerate() {
            let w_del = w.clone();
            unk_chips = unk_chips.child(
                div()
                    .id(("unk-word", i))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded(px(7.0))
                    .bg(with_alpha(th.red, 0.12))
                    .border_1()
                    .border_color(with_alpha(th.red, 0.35))
                    .text_size(th.sz(13.0))
                    .text_color(th.red_ink)
                    .child(w.clone())
                    .child(
                        div()
                            .id(("unk-del", i))
                            .cursor(CursorStyle::PointingHand)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if ko {
                                    this.store
                                        .known
                                        .lang_words_mut(lang)
                                        .expect("not Chinese")
                                        .unknown
                                        .retain(|x| x != &w_del);
                                } else {
                                    this.store.known.unknown.retain(|x| x != &w_del);
                                }
                                let _ = this.store.known.save();
                                this.trigger_library_recompute(cx);
                            }))
                            .child(icon(Icon::X, 11.0, false, th.red_ink)),
                    ),
            );
        }
        unk_chips.into_any_element()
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
                    .child(kicker(
                        format!("MANUALLY MARKED KNOWN ({})", marked.len()),
                        th.muted,
                    ))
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
                                    button(
                                        "man-clear-all",
                                        "Clear all",
                                        None,
                                        ButtonVariant::Ghost,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if ko {
                                                this.store
                                                    .known
                                                    .lang_words_mut(lang)
                                                    .expect("not Chinese")
                                                    .marked
                                                    .clear();
                                            } else {
                                                this.store.known.marked.clear();
                                            }
                                            let _ = this.store.known.save();
                                            this.trigger_library_recompute(cx);
                                            this.push_toast(
                                                "Cleared all manually marked words",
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
                            "+ Add word",
                            None,
                            ButtonVariant::Primary,
                            false,
                            th,
                        )
                        .h(th.sz(32.0))
                        .px(px(12.0))
                        .on_click(cx.listener(move |this, _, win, cx| {
                            let text = this.add_word_input.read(cx).value.trim().to_owned();
                            if !text.is_empty() {
                                if ko {
                                    this.store.known.mark_lang(lang, &text, true);
                                } else {
                                    this.store.known.marked.retain(|w| w != &text);
                                    this.store.known.marked.push(text.clone());
                                    this.store.known.unknown.retain(|w| w != &text);
                                }
                                let _ = this.store.known.save();
                                this.add_word_input.update(cx, |inp, cx| inp.clear(win, cx));
                                this.trigger_library_recompute(cx);
                                this.push_toast(format!("Marked “{text}” known"), cx);
                            }
                        })),
                    ),
            )
            .child(chips),
    );

    if !unknown.is_empty() {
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
                        .child(kicker(
                            format!("MARKED UNKNOWN ({}) — CLICK × TO RESTORE", unknown.len()),
                            th.red_ink,
                        ))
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

fn render_learned(app: &YeduApp, lang: Lang, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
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

    let mut c = card(th)
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(kicker(
            format!("BOOKS MARKED READ ({})", books.len()),
            th.muted,
        ));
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
                            Some(Icon::X),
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

    // Show words taught by books marked read (with option to take back / exclude)
    let mut learned_seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut learned_words: Vec<String> = Vec::new();
    for rb in &books {
        for w in &rb.words {
            if !taken_back.contains(w) && learned_seen.insert(w.as_str()) {
                learned_words.push(w.clone());
            }
        }
    }
    if !learned_words.is_empty() {
        let mut chips = div().flex().flex_wrap().gap(px(5.0));
        for (i, w) in learned_words.iter().take(200).enumerate() {
            let w_ex = w.clone();
            chips = chips.child(
                div()
                    .id(("lrn-w", i))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(6.0))
                    .bg(th.mantle)
                    .border_1()
                    .border_color(th.hairline)
                    .text_size(th.sz(12.5))
                    .text_color(th.text)
                    .child(w.clone())
                    .child(
                        div()
                            .id(("lrn-w-ex", i))
                            .cursor(CursorStyle::PointingHand)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let target = if ko {
                                    &mut this
                                        .store
                                        .known
                                        .lang_words_mut(lang)
                                        .expect("not Chinese")
                                        .taken_back
                                } else {
                                    &mut this.store.known.taken_back
                                };
                                if !target.contains(&w_ex) {
                                    target.push(w_ex.clone());
                                }
                                let _ = this.store.known.save();
                                this.trigger_library_recompute(cx);
                            }))
                            .child(icon(Icon::X, 10.0, false, th.muted)),
                    ),
            );
        }
        root = root.child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker(
                    format!(
                        "WORDS LEARNED FROM READING ({} TOTAL · CLICK × TO EXCLUDE)",
                        fmt_int(learned_words.len() as u64)
                    ),
                    th.muted,
                ))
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
                            .child(icon(Icon::X, 10.0, false, th.peach_ink)),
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

fn render_looked_up(app: &YeduApp, lang: Lang, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let ko = !lang.is_zh();
    let mut lookups = rs::lookups(lang);
    lookups.sort_by_key(|l| std::cmp::Reverse(l.count));
    let min_c = app.lookup_min_count;
    let hide_known = app.lookup_hide_known;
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
    });

    let mut c = card(th).p(px(18.0)).flex().flex_col().gap(px(10.0)).child(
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
                            None,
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
    );

    if lookups.is_empty() {
        c = c.child(
            div()
                .text_size(th.sz(13.0))
                .text_color(th.subtext1)
                .child("No lookup history matches the current filter."),
        );
    } else {
        let row_data: std::sync::Arc<Vec<(String, u32, bool)>> = std::sync::Arc::new(
            lookups
                .iter()
                .map(|l| {
                    (
                        l.word.clone(),
                        l.count,
                        marked_set.contains(l.word.as_str()),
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
                    let Some((word, count, is_marked)) = row_data.get(i) else {
                        continue;
                    };
                    let w_mark = word.clone();
                    let w_forget = word.clone();
                    let is_marked = *is_marked;
                    let ent_mark = ent.clone();
                    let ent_forget = ent.clone();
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
                                                    .flex_none()
                                                    .text_size(th_c.sz(11.5))
                                                    .text_color(th_c.muted)
                                                    .child(format!("{count}×")),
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
                                            .when(!is_marked, |d| {
                                                d.child(
                                                    button(
                                                        ("lu-mark", i),
                                                        "+ Known",
                                                        None,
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
                                                    None,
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
    let chips_per_row: usize = if th.ui_scale >= 1.3 {
        3
    } else if th.ui_scale >= 1.12 {
        4
    } else {
        5
    };
    let chip_row_h = (36.0 * th.ui_scale).round();
    let chips: gpui::AnyElement = if names.len() > 25 {
        let row_count = names.len().div_ceil(chips_per_row);
        let list_h = ((row_count as f32) * chip_row_h).min(300.0 * th.ui_scale);
        let names_arc = std::sync::Arc::new(names.clone());
        let th_c = *th;
        let ent = cx.entity().clone();
        bind_nested_uniform_list_scroll(
            gpui::uniform_list("vocab-names-list", row_count, move |range, _win, _cx| {
                let mut out = Vec::with_capacity(range.len());
                for r in range {
                    let start = r * chips_per_row;
                    let end = (start + chips_per_row).min(names_arc.len());
                    let mut row_el = div()
                        .w_full()
                        .overflow_hidden()
                        .pb(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0));
                    for (offset, w) in names_arc[start..end].iter().enumerate() {
                        let i = start + offset;
                        let w_del = w.clone();
                        let ent_c = ent.clone();
                        row_el = row_el.child(
                            div()
                                .id(("name-chip", i))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(9.0))
                                .py(px(4.0))
                                .rounded(px(7.0))
                                .bg(th_c.mantle)
                                .border_1()
                                .border_color(th_c.hairline)
                                .text_size(th_c.sz(13.0))
                                .text_color(th_c.text)
                                .child(w.clone())
                                .child(
                                    div()
                                        .id(("name-del", i))
                                        .cursor(CursorStyle::PointingHand)
                                        .on_click(move |_, _, cx| {
                                            ent_c.update(cx, |this, cx| {
                                                if ko {
                                                    this.store
                                                        .known
                                                        .lang_words_mut(lang)
                                                        .expect("not Chinese")
                                                        .names
                                                        .retain(|x| x != &w_del);
                                                    let _ = this.store.known.save();
                                                } else {
                                                    let (mut cur, _) = hanstat::load_user_dict();
                                                    cur.retain(|x| x != &w_del);
                                                    let _ = hanstat::save_user_dict(&cur);
                                                    invalidate_user_dict_cache();
                                                }
                                                this.push_toast(
                                                    format!("Removed “{w_del}” from Names & terms"),
                                                    cx,
                                                );
                                            });
                                        })
                                        .child(icon(Icon::X, 11.0, false, th_c.muted)),
                                ),
                        );
                    }
                    out.push(row_el.into_any_element());
                }
                out
            })
            .w_full()
            .h(px(list_h)),
            app.nested_list_scroll("vocab-names-list"),
        )
        .into_any_element()
    } else {
        let mut chips = div().flex().flex_wrap().gap(px(6.0));
        for (i, w) in names.iter().enumerate() {
            let w_del = w.clone();
            chips = chips.child(
                div()
                    .id(("name-chip", i))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded(px(7.0))
                    .bg(th.mantle)
                    .border_1()
                    .border_color(th.hairline)
                    .text_size(th.sz(13.0))
                    .text_color(th.text)
                    .child(w.clone())
                    .child(
                        div()
                            .id(("name-del", i))
                            .cursor(CursorStyle::PointingHand)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if ko {
                                    this.store
                                        .known
                                        .lang_words_mut(lang)
                                        .expect("not Chinese")
                                        .names
                                        .retain(|x| x != &w_del);
                                    let _ = this.store.known.save();
                                } else {
                                    let (mut cur, _) = hanstat::load_user_dict();
                                    cur.retain(|x| x != &w_del);
                                    let _ = hanstat::save_user_dict(&cur);
                                    invalidate_user_dict_cache();
                                }
                                this.push_toast(
                                    format!("Removed “{w_del}” from Names & terms"),
                                    cx,
                                );
                            }))
                            .child(icon(Icon::X, 11.0, false, th.muted)),
                    ),
            );
        }
        chips.into_any_element()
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
                .child(kicker(format!("NAMES & TERMS ({})", names.len()), th.muted))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button(
                                "names-export",
                                "Export…",
                                Some(Icon::FloppyDisk),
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
                                button(
                                    "names-clear",
                                    "Remove all",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(px(9.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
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
                                        }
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
                        "+ Add name",
                        None,
                        ButtonVariant::Primary,
                        false,
                        th,
                    )
                    .h(th.sz(32.0))
                    .px(px(12.0))
                    .on_click(cx.listener(move |this, _, win, cx| {
                        let text = this.add_word_input.read(cx).value.trim().to_owned();
                        if !text.is_empty() {
                            if ko {
                                if !this
                                    .store
                                    .known
                                    .lang_words_mut(lang)
                                    .expect("not Chinese")
                                    .names
                                    .contains(&text)
                                {
                                    this.store
                                        .known
                                        .lang_words_mut(lang)
                                        .expect("not Chinese")
                                        .names
                                        .push(text.clone());
                                    let _ = this.store.known.save();
                                }
                            } else {
                                let (mut cur, _) = hanstat::load_user_dict();
                                if !cur.contains(&text) {
                                    cur.push(text.clone());
                                    let _ = hanstat::save_user_dict(&cur);
                                    invalidate_user_dict_cache();
                                }
                            }
                            this.add_word_input.update(cx, |inp, cx| inp.clear(win, cx));
                            this.push_toast(format!("Added “{text}” to Names & terms"), cx);
                        }
                    })),
                ),
        )
        .child(chips)
}

fn render_matching(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    div().flex().flex_col().gap(px(16.0)).child(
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
                            .child("Fold Traditional and Simplified Chinese variants when matching books against Anki, HSK/TOCFL levels, word lists, and books marked read — always available even without an Anki collection."),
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
                        this.trigger_library_recompute(cx);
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
    )
}
