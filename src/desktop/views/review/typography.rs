//! Flashcard per-part typography UI:
//! - Floating `Aa` popover during Study (`render_study_popover`)
//! - Full interactive preview modal from Settings > Review and Deck Options (`render_modal`)
//! - Per-device JSON persistence (`card-typography.json`)

use super::art::Art;
use super::card::{CardEvent, CardView};
use super::parts::slider;
use crate::app::{ActiveModal, YeduApp};
use crate::components::{
    ButtonVariant, button, divider_h, icon_button, kicker, menu_row_trailing, modal_frame,
    popover_surface, segmented_item, segmented_track, tip, toggle_switch,
};
use crate::fonts::{active_reader_font_for_script, ensure_reader_font_loaded, weight_name};
use crate::icons::{FONT_UI, Icon, icon};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Context, CursorStyle, Div, Entity, FontWeight, MouseButton, SharedString, Stateful,
    Subscription, Window, deferred, div, prelude::*, px, rems,
};
use hanstat_reading_core::lang::Lang;
use hanstat_review::today::Row as DeckRow;
use hanstat_review::typography::{
    CardFontChoice, CardPart, CardTypographyPrefs, MAX_SCALE, MIN_SCALE, ScriptKey, clamp_scale,
    sample_card,
};
use std::path::PathBuf;
use std::sync::Arc;

/// Transient UI state for editing flashcard typography (Study popover + Settings/Deck modal).
pub struct CardTypographyUiState {
    pub study_open: bool,
    pub script: ScriptKey,
    pub deck_scope: Option<i64>,
    pub selected_part: CardPart,
    pub font_menu_open: bool,
    pub deck_menu_open: bool,
    pub preview_answer: bool,
    pub preview_card: Option<Entity<CardView>>,
    pub preview_art: Option<Entity<Art>>,
    pub preview_script: Option<ScriptKey>,
    pub _preview_sub: Option<Subscription>,
}

impl Default for CardTypographyUiState {
    fn default() -> Self {
        Self {
            study_open: false,
            script: ScriptKey::ZhHans,
            deck_scope: None,
            selected_part: CardPart::Word,
            font_menu_open: false,
            deck_menu_open: false,
            preview_answer: true,
            preview_card: None,
            preview_art: None,
            preview_script: None,
            _preview_sub: None,
        }
    }
}

fn prefs_path() -> PathBuf {
    hanstat::models::app_dir().join("card-typography.json")
}

pub fn load_card_typography() -> CardTypographyPrefs {
    let path = prefs_path();
    match std::fs::read_to_string(&path) {
        Ok(raw) => CardTypographyPrefs::from_json(&raw),
        Err(_) => CardTypographyPrefs::default(),
    }
}

pub fn save_card_typography(prefs: &CardTypographyPrefs) {
    let path = prefs_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    let json = prefs.to_json_pretty();
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// Sample string in the target script for font dropdown previews.
fn script_sample(script: ScriptKey) -> &'static str {
    match script {
        ScriptKey::ZhHans => "他在十字路口彷徨了许久",
        ScriptKey::ZhHant => "他在十字路口彷徨了許久",
        ScriptKey::Ja => "黄昏の空が赤く染まった",
        ScriptKey::Ko => "붉은 노을이 바다 위로 번졌다",
        ScriptKey::Latin => "Soft crepuscular light",
    }
}

fn active_reader_font_label(app: &YeduApp, script: ScriptKey) -> String {
    active_reader_font_for_script(
        &app.reader_prefs,
        &app.reader_fonts,
        script.lang(),
        script.is_traditional(),
    )
}

fn font_choice_short_label(app: &YeduApp, choice: &CardFontChoice, script: ScriptKey) -> String {
    match choice {
        CardFontChoice::Auto => "Default".to_owned(),
        CardFontChoice::Reader => format!("Reader ({})", active_reader_font_label(app, script)),
        CardFontChoice::Ui => "App UI".to_owned(),
        CardFontChoice::Family(name) => name.clone(),
    }
}

fn font_choice_full_label(
    app: &YeduApp,
    choice: &CardFontChoice,
    part: CardPart,
    script: ScriptKey,
) -> String {
    match choice {
        CardFontChoice::Auto => {
            if part == CardPart::Dictionary {
                format!("Default ({})", crate::icons::popup_body_font(script.lang()))
            } else if part.auto_uses_reader_font(script) {
                format!(
                    "Default · Reader ({})",
                    active_reader_font_label(app, script)
                )
            } else {
                "Default · App UI".to_owned()
            }
        }
        CardFontChoice::Reader => {
            format!(
                "Follow reader font ({})",
                active_reader_font_label(app, script)
            )
        }
        CardFontChoice::Ui => "Follow app UI font".to_owned(),
        CardFontChoice::Family(name) => app
            .reader_fonts
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
            .map(|f| f.label())
            .unwrap_or_else(|| format!("{name} (not installed)")),
    }
}

/// Real upright weights available for the resolved font of `(part, script, choice)`.
fn available_weights_for(
    app: &YeduApp,
    choice: &CardFontChoice,
    part: CardPart,
    script: ScriptKey,
) -> Vec<u16> {
    let family_name: Option<String> = match choice {
        CardFontChoice::Family(name) => Some(name.clone()),
        CardFontChoice::Reader => Some(active_reader_font_label(app, script)),
        CardFontChoice::Auto if part.auto_uses_reader_font(script) => {
            Some(active_reader_font_label(app, script))
        }
        CardFontChoice::Ui | CardFontChoice::Auto => return vec![400, 500, 600],
    };
    if let Some(name) = family_name
        && let Some(fam) = app
            .reader_fonts
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(&name))
        && !fam.available_weights().is_empty()
    {
        return fam.available_weights().to_vec();
    }
    vec![400, 500, 600]
}

// -----------------------------------------------------------------------
// App methods for manipulating card typography
// -----------------------------------------------------------------------

impl YeduApp {
    pub fn ensure_card_typography_loaded(&mut self) {
        if !self.review.typography_loaded {
            self.review.typography = load_card_typography();
            self.review.typography_loaded = true;
        }
    }

    pub fn deck_chain(&self, deck_id: Option<i64>) -> Vec<i64> {
        let Some(mut cur) = deck_id else {
            return Vec::new();
        };
        let Some(decks) = self.review.summary.as_ref().map(|s| &s.decks) else {
            return vec![cur];
        };
        let mut chain = Vec::new();
        for _ in 0..32 {
            if chain.contains(&cur) {
                break;
            }
            chain.push(cur);
            let Some(parent) = decks.iter().find(|d| d.id == cur).and_then(|d| d.parent) else {
                break;
            };
            cur = parent;
        }
        chain
    }

    pub fn toggle_study_typography(&mut self, cx: &mut Context<Self>) {
        self.ensure_card_typography_loaded();
        self.close_all_popups();
        let next = !self.review.typo_ui.study_open;
        self.review.typo_ui.study_open = next;
        self.review.typo_ui.font_menu_open = false;
        self.review.typo_ui.deck_menu_open = false;
        if let Some(s) = self.review.study.as_mut() {
            s.menu = false;
            s.kind_menu = false;
        }
        if next && let Some(shown) = self.review.study.as_ref().and_then(|s| s.shown()).cloned() {
            let script = ScriptKey::of(shown.drawn.lang, shown.drawn.traditional);
            self.review.typo_ui.script = script;
            let deck_id = shown.card.deck;
            self.review.typo_ui.deck_scope = if self.review.typography.has_deck_override(deck_id) {
                Some(deck_id)
            } else {
                None
            };
        }
        cx.notify();
    }

    pub fn open_card_typography_modal(
        &mut self,
        script: Option<ScriptKey>,
        deck_scope: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        self.ensure_card_typography_loaded();
        self.review.typo_ui.study_open = false;
        self.review.typo_ui.font_menu_open = false;
        self.review.typo_ui.deck_menu_open = false;
        self.review.typo_ui.script = script.unwrap_or_else(|| {
            let lang = self
                .store
                .settings
                .studied_languages
                .first()
                .copied()
                .unwrap_or(self.library_lang);
            ScriptKey::of(Some(lang), false)
        });
        self.review.typo_ui.deck_scope = deck_scope;
        self.push_modal(ActiveModal::CardTypography);
        cx.notify();
    }

    pub fn mutate_card_typography(
        &mut self,
        f: impl FnOnce(&mut CardTypographyPrefs),
        cx: &mut Context<Self>,
    ) {
        self.ensure_card_typography_loaded();
        f(&mut self.review.typography);
        self.review.typography.sanitize();
        save_card_typography(&self.review.typography);
        // Load any newly picked custom font into GPUI immediately.
        let names = self.review.typography.all_custom_families();
        for name in &names {
            ensure_reader_font_loaded(&mut self.reader_fonts, name, cx);
        }
        cx.notify();
    }
}

// -----------------------------------------------------------------------
// Shared Scope & Part Editor Controls
// -----------------------------------------------------------------------

fn scope_bar(
    app: &YeduApp,
    script: ScriptKey,
    study_deck_id: i64,
    in_deck_scope: bool,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let d_count = app.review.typography.deck_override_count(study_deck_id);
    let mut track = segmented_track(th).w_full();
    let lang_item = segmented_item(
        "typo-scope-lang",
        format!("{} · All decks", script.label()),
        !in_deck_scope,
        th,
    )
    .flex_1()
    .on_click(cx.listener(|app, _, _, cx| {
        app.review.typo_ui.deck_scope = None;
        app.review.typo_ui.font_menu_open = false;
        cx.notify();
    }));

    let deck_label = if d_count > 0 {
        format!("This deck ({d_count})")
    } else {
        "This deck".to_owned()
    };
    let deck_item = segmented_item("typo-scope-deck", deck_label, in_deck_scope, th)
        .flex_1()
        .on_click(cx.listener(move |app, _, _, cx| {
            app.review.typo_ui.deck_scope = Some(study_deck_id);
            app.review.typo_ui.font_menu_open = false;
            cx.notify();
        }));

    track = track.child(lang_item).child(deck_item);
    track
}

#[allow(clippy::too_many_arguments)]
fn scale_and_front_card(
    app: &YeduApp,
    script: ScriptKey,
    deck_scope: Option<i64>,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let chain = app.deck_chain(deck_scope);
    let resolved = app.review.typography.resolve(script, &chain);
    let is_deck = deck_scope.is_some();
    let deck_has_scale = deck_scope
        .and_then(|id| app.review.typography.deck_scope(id))
        .is_some_and(|s| s.scale.is_some());
    let pct = (resolved.scale * 100.0).round() as u32;
    let accent_ink = if is_deck { th.teal_ink } else { th.mauve_ink };
    let can_dec = resolved.scale > MIN_SCALE + 0.001;
    let can_inc = resolved.scale < MAX_SCALE - 0.001;

    let step_btn = |id: &'static str, which: Icon, enabled: bool| {
        let fg = if enabled { th.text } else { th.disabled };
        div()
            .id(id)
            .size(th.sz(24.0))
            .rounded(px(6.0))
            .bg(th.surface0)
            .border_1()
            .border_color(th.card_border)
            .flex()
            .items_center()
            .justify_center()
            .when(enabled, |d| {
                d.cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(th.surface1))
            })
            .child(icon(which, 12.0, false, fg))
    };

    div()
        .w_full()
        .p(px(10.0))
        .rounded(px(10.0))
        .bg(th.base)
        .border_1()
        .border_color(th.hairline)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(rems(12.5 / 16.0))
                        .text_color(th.text)
                        .child(if is_deck && !deck_has_scale {
                            "Overall scale (inherited)"
                        } else {
                            "Overall scale"
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(step_btn("typo-scale-dec", Icon::Remove, can_dec).when(
                            can_dec,
                            |b| {
                                b.on_click(cx.listener(move |app, _, _, cx| {
                                    let cur = app
                                        .review
                                        .typography
                                        .resolve(script, &app.deck_chain(deck_scope))
                                        .scale;
                                    let next = clamp_scale(cur - 0.05);
                                    app.mutate_card_typography(
                                        |p| match deck_scope {
                                            Some(id) => p.deck_scope_mut(id).scale = Some(next),
                                            None => {
                                                p.script_scope_mut(script).scale =
                                                    ((next - 1.0).abs() >= 0.001).then_some(next)
                                            }
                                        },
                                        cx,
                                    );
                                }))
                            },
                        ))
                        .child(
                            div()
                                .id("typo-scale-reset")
                                .min_w(th.sz(42.0))
                                .text_center()
                                .cursor(CursorStyle::PointingHand)
                                .text_size(rems(12.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if pct != 100 { accent_ink } else { th.subtext1 })
                                .tooltip(tip(
                                    if is_deck {
                                        "Click to inherit scale"
                                    } else {
                                        "Click to reset to 100%"
                                    },
                                    th.dark,
                                ))
                                .child(format!("{pct}%"))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.mutate_card_typography(
                                        |p| match deck_scope {
                                            Some(id) => p.deck_scope_mut(id).scale = None,
                                            None => p.script_scope_mut(script).scale = None,
                                        },
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            step_btn("typo-scale-inc", Icon::Add, can_inc).when(can_inc, |b| {
                                b.on_click(cx.listener(move |app, _, _, cx| {
                                    let cur = app
                                        .review
                                        .typography
                                        .resolve(script, &app.deck_chain(deck_scope))
                                        .scale;
                                    let next = clamp_scale(cur + 0.05);
                                    app.mutate_card_typography(
                                        |p| match deck_scope {
                                            Some(id) => p.deck_scope_mut(id).scale = Some(next),
                                            None => {
                                                p.script_scope_mut(script).scale =
                                                    ((next - 1.0).abs() >= 0.001).then_some(next)
                                            }
                                        },
                                        cx,
                                    );
                                }))
                            }),
                        ),
                ),
        )
        .child(divider_h(th))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(rems(12.5 / 16.0))
                        .text_color(th.text)
                        .child("Larger on question side"),
                )
                .child(
                    toggle_switch("typo-larger-q", resolved.larger_question, th).on_click(
                        cx.listener(move |app, _, _, cx| {
                            let cur = app
                                .review
                                .typography
                                .resolve(script, &app.deck_chain(deck_scope))
                                .larger_question;
                            let next = !cur;
                            app.mutate_card_typography(
                                |p| match deck_scope {
                                    Some(id) => p.deck_scope_mut(id).larger_question = Some(next),
                                    None => {
                                        p.script_scope_mut(script).larger_question =
                                            (!next).then_some(false)
                                    }
                                },
                                cx,
                            );
                        }),
                    ),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn part_editor_controls(
    app: &YeduApp,
    part: CardPart,
    script: ScriptKey,
    deck_scope: Option<i64>,
    study_deck_id: Option<i64>,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let is_deck = deck_scope.is_some();
    let chain = app.deck_chain(deck_scope);
    let resolved = app.review.typography.resolve(script, &chain);
    let r_part = resolved.part(part);
    let lang_resolved = app.review.typography.resolve(script, &[]);
    let lang_part = lang_resolved.part(part);

    let deck_po = deck_scope
        .and_then(|id| app.review.typography.deck_scope(id))
        .and_then(|s| s.part(part));
    let lang_po = app
        .review
        .typography
        .script_scope(script)
        .and_then(|s| s.part(part));

    let can_reset = if is_deck {
        deck_po.is_some()
    } else {
        lang_po.is_some()
    };
    let (accent, accent_ink) = if is_deck {
        (th.teal, th.teal_ink)
    } else {
        (th.mauve, th.mauve_ink)
    };
    let soft_bg = with_alpha(accent, if th.dark { 0.16 } else { 0.11 });

    // Warn when editing Language scope while the current study deck overrides this part
    let study_deck_overrides_this = !is_deck
        && study_deck_id
            .and_then(|id| app.review.typography.deck_scope(id))
            .and_then(|s| s.part(part))
            .is_some();

    let font_label = if is_deck && deck_po.and_then(|p| p.font.as_ref()).is_none() {
        format!(
            "Inherited · {}",
            font_choice_short_label(app, &lang_part.font, script)
        )
    } else {
        font_choice_full_label(app, &r_part.font, part, script)
    };

    let font_open = app.review.typo_ui.font_menu_open;
    let weights = available_weights_for(app, &r_part.font, part, script);
    let effective_weight =
        r_part
            .weight
            .unwrap_or(if part == CardPart::Reading { 500 } else { 400 });
    let (min_sz, max_sz, step_sz) = part.size_bounds();
    let cur_sz = r_part.size;
    let norm = ((cur_sz - min_sz) / (max_sz - min_sz)).clamp(0.0, 1.0);

    let mut box_ = div().flex().flex_col().gap(px(9.0)).pt(px(8.0));

    if study_deck_overrides_this && let Some(did) = study_deck_id {
        let deck_name = app.deck_name(did);
        box_ = box_.child(
            div()
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(7.0))
                .bg(with_alpha(th.teal, if th.dark { 0.15 } else { 0.10 }))
                .border_1()
                .border_color(with_alpha(th.teal, 0.45))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .text_size(rems(11.0 / 16.0))
                .text_color(th.teal_ink)
                .child(
                    div()
                        .truncate()
                        .child(format!("{deck_name} overrides this")),
                )
                .child(
                    div()
                        .id("typo-jump-deck")
                        .flex_none()
                        .cursor(CursorStyle::PointingHand)
                        .font_weight(FontWeight::SEMIBOLD)
                        .underline()
                        .child("Edit deck")
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.review.typo_ui.deck_scope = Some(did);
                            app.review.typo_ui.font_menu_open = false;
                            cx.notify();
                        })),
                ),
        );
    }

    // 1. Font row + expandable dropdown
    let mut font_wrap = div().flex().flex_col().gap(px(4.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(rems(11.5 / 16.0))
                    .text_color(th.muted)
                    .child(
                        if is_deck && deck_po.and_then(|p| p.font.as_ref()).is_some() {
                            "Font · deck override"
                        } else {
                            "Font"
                        },
                    ),
            )
            .when(can_reset, |d| {
                let lbl = if is_deck {
                    format!("Inherit {}", script.label())
                } else {
                    format!("Reset {}", part.short_label().to_lowercase())
                };
                d.child(
                    div()
                        .id("typo-reset-part")
                        .cursor(CursorStyle::PointingHand)
                        .text_size(rems(11.0 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(accent_ink)
                        .child(lbl)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.review.typo_ui.font_menu_open = false;
                            app.mutate_card_typography(
                                |p| match deck_scope {
                                    Some(id) => {
                                        p.deck_scope_mut(id).parts.remove(&part);
                                    }
                                    None => {
                                        p.script_scope_mut(script).parts.remove(&part);
                                    }
                                },
                                cx,
                            );
                        })),
                )
            }),
    );

    font_wrap = font_wrap.child(
        div()
            .id("typo-font-trigger")
            .w_full()
            .h(th.sz(30.0))
            .px(px(9.0))
            .rounded(px(7.0))
            .bg(th.surface0)
            .border_1()
            .border_color(if font_open { accent } else { th.card_border })
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(th.surface1))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .on_click(cx.listener(move |app, _, _, cx| {
                app.review.typo_ui.font_menu_open = !app.review.typo_ui.font_menu_open;
                if app.review.typo_ui.font_menu_open {
                    let langs = [script.lang(), Lang::En];
                    crate::fonts::load_listed_fonts(&mut app.reader_fonts, &langs, cx);
                }
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(rems(12.0 / 16.0))
                    .text_color(th.text)
                    .child(font_label),
            )
            .child(icon(
                if font_open {
                    Icon::Collapse
                } else {
                    Icon::Expand
                },
                11.0,
                false,
                th.muted,
            )),
    );

    if font_open {
        font_wrap = font_wrap.child(font_picker_list(
            app, part, script, deck_scope, r_part, lang_part, accent, accent_ink, soft_bg, th, cx,
        ));
    }

    box_ = box_.child(font_wrap);

    // 2. Weight pills (when >1 real upright weight)
    if weights.len() > 1 {
        let mut pills = div().flex().flex_wrap().gap(px(4.0));
        for &w in &weights {
            let active = effective_weight == w;
            pills = pills.child(
                div()
                    .id(("typo-weight", w as usize))
                    .h(th.sz(24.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .bg(if active { soft_bg } else { th.surface0 })
                    .border_1()
                    .border_color(if active { accent } else { th.card_border })
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(th.surface1))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(rems(11.0 / 16.0))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { accent_ink } else { th.subtext1 })
                    .tooltip(tip(format!("{w} · {}", weight_name(w)), th.dark))
                    .child(weight_name(w))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.mutate_card_typography(
                            |p| match deck_scope {
                                Some(id) => p.deck_scope_mut(id).part_mut(part).weight = Some(w),
                                None => p.script_scope_mut(script).part_mut(part).weight = Some(w),
                            },
                            cx,
                        );
                    })),
            );
        }
        box_ = box_.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(rems(11.5 / 16.0))
                        .text_color(th.muted)
                        .child("Weight")
                        .child(format!(
                            "{effective_weight} · {}",
                            weight_name(effective_weight)
                        )),
                )
                .child(pills),
        );
    }

    // 3. Size stepper + slider
    let can_dec = cur_sz > min_sz + 0.05;
    let can_inc = cur_sz < max_sz - 0.05;
    let size_label = if part == CardPart::Word {
        "Size (back target)"
    } else {
        "Size"
    };
    let size_text = if (cur_sz - cur_sz.round()).abs() < 0.05 {
        format!("{} px", cur_sz.round() as i32)
    } else {
        format!("{cur_sz:.1} px")
    };

    let sz_btn = |id: &'static str, which: Icon, enabled: bool| {
        let fg = if enabled { th.text } else { th.disabled };
        div()
            .id(id)
            .size(th.sz(24.0))
            .rounded(px(6.0))
            .bg(th.surface0)
            .border_1()
            .border_color(th.card_border)
            .flex()
            .items_center()
            .justify_center()
            .when(enabled, |d| {
                d.cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(th.surface1))
            })
            .child(icon(which, 12.0, false, fg))
    };

    let slider_el = slider("typo-size-slider", norm, th, cx, move |app, at, cx| {
        let raw = min_sz + at * (max_sz - min_sz);
        let snapped = (raw / step_sz).round() * step_sz;
        let next = part.clamp_size(snapped);
        let cur = app
            .review
            .typography
            .resolve(script, &app.deck_chain(deck_scope))
            .part(part)
            .size;
        if (cur - next).abs() >= 0.05 {
            app.mutate_card_typography(
                |p| match deck_scope {
                    Some(id) => p.deck_scope_mut(id).part_mut(part).size = Some(next),
                    None => {
                        p.script_scope_mut(script).part_mut(part).size =
                            ((next - part.default_size()).abs() >= 0.05).then_some(next)
                    }
                },
                cx,
            );
        }
    })
    .w_full();

    let mut sz_wrap = div()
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
                        .text_size(rems(11.5 / 16.0))
                        .text_color(th.muted)
                        .child(size_label),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            sz_btn("typo-sz-dec", Icon::Remove, can_dec).when(can_dec, |b| {
                                b.on_click(cx.listener(move |app, _, _, cx| {
                                    let cur = app
                                        .review
                                        .typography
                                        .resolve(script, &app.deck_chain(deck_scope))
                                        .part(part)
                                        .size;
                                    let next = part
                                        .clamp_size(((cur - step_sz) / step_sz).round() * step_sz);
                                    app.mutate_card_typography(
                                        |p| match deck_scope {
                                            Some(id) => {
                                                p.deck_scope_mut(id).part_mut(part).size =
                                                    Some(next)
                                            }
                                            None => {
                                                p.script_scope_mut(script).part_mut(part).size =
                                                    ((next - part.default_size()).abs() >= 0.05)
                                                        .then_some(next)
                                            }
                                        },
                                        cx,
                                    );
                                }))
                            }),
                        )
                        .child(
                            div()
                                .min_w(th.sz(48.0))
                                .text_center()
                                .text_size(rems(12.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(size_text),
                        )
                        .child(
                            sz_btn("typo-sz-inc", Icon::Add, can_inc).when(can_inc, |b| {
                                b.on_click(cx.listener(move |app, _, _, cx| {
                                    let cur = app
                                        .review
                                        .typography
                                        .resolve(script, &app.deck_chain(deck_scope))
                                        .part(part)
                                        .size;
                                    let next = part
                                        .clamp_size(((cur + step_sz) / step_sz).round() * step_sz);
                                    app.mutate_card_typography(
                                        |p| match deck_scope {
                                            Some(id) => {
                                                p.deck_scope_mut(id).part_mut(part).size =
                                                    Some(next)
                                            }
                                            None => {
                                                p.script_scope_mut(script).part_mut(part).size =
                                                    ((next - part.default_size()).abs() >= 0.05)
                                                        .then_some(next)
                                            }
                                        },
                                        cx,
                                    );
                                }))
                            }),
                        ),
                ),
        )
        .child(slider_el);

    if part == CardPart::Word && resolved.larger_question {
        let q_max = (cur_sz * resolved.scale * (112.0 / 62.0))
            .clamp(22.0, 180.0)
            .round() as i32;
        sz_wrap = sz_wrap.child(
            div()
                .text_size(rems(10.5 / 16.0))
                .text_color(th.muted)
                .child(format!(
                    "Question side auto-scales up to {q_max} px (shrinks to fit long words)."
                )),
        );
    }

    box_.child(sz_wrap)
}

#[allow(clippy::too_many_arguments)]
fn font_picker_list(
    app: &YeduApp,
    part: CardPart,
    script: ScriptKey,
    deck_scope: Option<i64>,
    r_part: &hanstat_review::typography::ResolvedPart,
    lang_part: &hanstat_review::typography::ResolvedPart,
    _accent: gpui::Hsla,
    accent_ink: gpui::Hsla,
    soft_bg: gpui::Hsla,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let is_deck = deck_scope.is_some();
    let deck_font = deck_scope
        .and_then(|id| app.review.typography.deck_scope(id))
        .and_then(|s| s.part(part))
        .and_then(|p| p.font.as_ref());
    let hover_bg = th.hover_fill;

    let apply_choice =
        move |app: &mut YeduApp, choice: Option<CardFontChoice>, cx: &mut Context<YeduApp>| {
            app.review.typo_ui.font_menu_open = false;
            app.mutate_card_typography(
                |p| match deck_scope {
                    Some(id) => {
                        let po = p.deck_scope_mut(id).part_mut(part);
                        po.font = choice;
                        po.weight = None;
                    }
                    None => {
                        let po = p.script_scope_mut(script).part_mut(part);
                        po.font = match choice {
                            Some(CardFontChoice::Auto) | None => None,
                            other => other,
                        };
                        po.weight = None;
                    }
                },
                cx,
            );
        };

    let opt_row = |id: SharedString,
                   label: String,
                   sample: Option<(&'static str, SharedString)>,
                   active: bool| {
        div()
            .id(id)
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(6.0))
            .bg(if active {
                soft_bg
            } else {
                gpui::transparent_black()
            })
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover_bg))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(rems(12.0 / 16.0))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { accent_ink } else { th.text })
                            .child(label),
                    )
                    .when_some(sample, |d, (txt, fam)| {
                        d.child(
                            div()
                                .font_family(fam)
                                .truncate()
                                .text_size(rems(11.0 / 16.0))
                                .text_color(th.muted)
                                .child(txt),
                        )
                    }),
            )
            .when(active, |d| {
                d.child(icon(Icon::Confirm, 11.0, false, accent_ink))
            })
    };

    let mut list = div()
        .id("typo-font-scroll")
        .max_h(th.sz(210.0))
        .overflow_y_scroll()
        .p(px(4.0))
        .rounded(px(8.0))
        .bg(th.mantle)
        .border_1()
        .border_color(th.card_border)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

    if is_deck {
        let active = deck_font.is_none();
        let lbl = format!(
            "Inherit from {} ({})",
            script.label(),
            font_choice_short_label(app, &lang_part.font, script)
        );
        list = list.child(
            opt_row("typo-font-inherit".into(), lbl, None, active)
                .on_click(cx.listener(move |app, _, _, cx| apply_choice(app, None, cx))),
        );
    }

    let is_auto = if is_deck {
        deck_font == Some(&CardFontChoice::Auto)
    } else {
        r_part.font == CardFontChoice::Auto
    };
    list = list
        .child(
            opt_row(
                "typo-font-auto".into(),
                font_choice_full_label(app, &CardFontChoice::Auto, part, script),
                None,
                is_auto,
            )
            .on_click(
                cx.listener(move |app, _, _, cx| apply_choice(app, Some(CardFontChoice::Auto), cx)),
            ),
        )
        .child(
            opt_row(
                "typo-font-reader".into(),
                font_choice_full_label(app, &CardFontChoice::Reader, part, script),
                None,
                if is_deck {
                    deck_font == Some(&CardFontChoice::Reader)
                } else {
                    r_part.font == CardFontChoice::Reader
                },
            )
            .on_click(
                cx.listener(move |app, _, _, cx| {
                    apply_choice(app, Some(CardFontChoice::Reader), cx)
                }),
            ),
        )
        .child(
            opt_row(
                "typo-font-ui".into(),
                "Follow app UI font".to_owned(),
                None,
                if is_deck {
                    deck_font == Some(&CardFontChoice::Ui)
                } else {
                    r_part.font == CardFontChoice::Ui
                },
            )
            .on_click(
                cx.listener(move |app, _, _, cx| apply_choice(app, Some(CardFontChoice::Ui), cx)),
            ),
        );

    let want_lang = script.lang();
    let matching: Vec<_> = app
        .reader_fonts
        .iter()
        .filter(|f| f.fits(want_lang))
        .collect();
    if !matching.is_empty() {
        list = list.child(
            div()
                .px(px(8.0))
                .pt(px(6.0))
                .pb(px(2.0))
                .child(kicker(format!("{} FONTS", script.label()), th.muted)),
        );
        let sample = script_sample(script);
        for (i, fam) in matching.iter().enumerate() {
            let name = fam.name.clone();
            let active = if is_deck {
                deck_font
                    .and_then(CardFontChoice::custom_family)
                    .is_some_and(|n| n.eq_ignore_ascii_case(&name))
            } else {
                r_part
                    .font
                    .custom_family()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&name))
            };
            list = list.child(
                opt_row(
                    SharedString::from(format!("typo-font-script-{i}")),
                    fam.label(),
                    Some((sample, SharedString::from(fam.render_family().to_owned()))),
                    active,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    apply_choice(app, Some(CardFontChoice::Family(name.clone())), cx)
                })),
            );
        }
    }

    // Bilingual Latin fonts for Meaning, Reading, Dictionary, Notes on CJK cards
    if !want_lang.is_latin() && part.allows_latin_fonts() {
        let latin_fams: Vec<_> = app
            .reader_fonts
            .iter()
            .filter(|f| f.fits(Lang::En) && !matching.iter().any(|m| m.name == f.name))
            .take(24)
            .collect();
        if !latin_fams.is_empty() {
            list = list.child(
                div()
                    .px(px(8.0))
                    .pt(px(6.0))
                    .pb(px(2.0))
                    .child(kicker("LATIN / BILINGUAL FONTS", th.muted)),
            );
            for (i, fam) in latin_fams.iter().enumerate() {
                let name = fam.name.clone();
                let active = if is_deck {
                    deck_font
                        .and_then(CardFontChoice::custom_family)
                        .is_some_and(|n| n.eq_ignore_ascii_case(&name))
                } else {
                    r_part
                        .font
                        .custom_family()
                        .is_some_and(|n| n.eq_ignore_ascii_case(&name))
                };
                list = list.child(
                    opt_row(
                        SharedString::from(format!("typo-font-latin-{i}")),
                        fam.label(),
                        Some((
                            "twilight; dusk; evening",
                            SharedString::from(fam.render_family().to_owned()),
                        )),
                        active,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        apply_choice(app, Some(CardFontChoice::Family(name.clone())), cx)
                    })),
                );
            }
        }
    }

    // Curated downloadable fonts not yet installed for this language
    let dl_offers: Vec<&'static hanstat::models::Model> = hanstat::models::all()
        .into_iter()
        .filter(|m| {
            hanstat::models::FONT_DOWNLOADS.iter().any(|spec| {
                spec.model.id == m.id
                    && (spec.lang == want_lang || (spec.lang.is_latin() && want_lang.is_latin()))
                    && !matching
                        .iter()
                        .any(|f| f.name.eq_ignore_ascii_case(spec.family))
            })
        })
        .collect();
    if !dl_offers.is_empty() {
        list = list.child(
            div()
                .px(px(8.0))
                .pt(px(6.0))
                .pb(px(2.0))
                .child(kicker("DOWNLOADABLE FONTS", th.muted)),
        );
        for (di, dl_model) in dl_offers.into_iter().enumerate() {
            let spec = hanstat::models::FONT_DOWNLOADS
                .iter()
                .find(|s| s.model.id == dl_model.id);
            let label = spec.map(|s| s.label).unwrap_or(dl_model.title);
            let mb = dl_model.total_bytes() as f64 / 1_000_000.0;
            let is_dl = app.model_downloading.as_deref() == Some(dl_model.title);
            list = list.child(
                div()
                    .id(("typo-font-dl", di))
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(hover_bg))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.download_model_bg(dl_model, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(11.5 / 16.0))
                            .text_color(th.text)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .text_size(rems(10.5 / 16.0))
                            .text_color(accent_ink)
                            .when(!is_dl, |d| {
                                d.child(icon(Icon::Download, 11.0, false, accent_ink))
                            })
                            .child(if is_dl {
                                "Downloading…".to_owned()
                            } else {
                                format!("{mb:.1} MB")
                            }),
                    ),
            );
        }
    }

    list
}

// -----------------------------------------------------------------------
// Surface A: Floating Study Popover (`Aa`)
// -----------------------------------------------------------------------

pub fn render_study_popover(
    app: &YeduApp,
    window: &Window,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let shown = app.review.study.as_ref().and_then(|s| s.shown());
    let script = shown
        .map(|s| ScriptKey::of(s.drawn.lang, s.drawn.traditional))
        .unwrap_or(app.review.typo_ui.script);
    let study_deck_id = shown.map(|s| s.card.deck);
    let deck_scope = app
        .review
        .typo_ui
        .deck_scope
        .filter(|&id| study_deck_id == Some(id));
    let is_deck = deck_scope.is_some();
    let selected = app.review.typo_ui.selected_part;
    let chain = app.deck_chain(deck_scope);
    let resolved = app.review.typography.resolve(script, &chain);
    let (accent, accent_ink) = if is_deck {
        (th.teal, th.teal_ink)
    } else {
        (th.mauve, th.mauve_ink)
    };
    let max_h = (f32::from(window.viewport_size().height) - 80.0 * th.ui_scale).max(320.0);

    let mut accordion = div().flex().flex_col().gap(px(5.0));
    for part in CardPart::ALL {
        let active = selected == part;
        let deck_mod = deck_scope
            .and_then(|id| app.review.typography.deck_scope(id))
            .and_then(|s| s.part(part))
            .is_some();
        let lang_mod = app
            .review
            .typography
            .script_scope(script)
            .and_then(|s| s.part(part))
            .is_some();
        let dot_on = if is_deck { deck_mod } else { lang_mod };
        let r_part = resolved.part(part);
        let font_summary = if is_deck && !deck_mod {
            "Inherited".to_owned()
        } else {
            font_choice_short_label(app, &r_part.font, script)
        };
        let sz_text = if (r_part.size - r_part.size.round()).abs() < 0.05 {
            format!("{}px", r_part.size.round() as i32)
        } else {
            format!("{:.1}px", r_part.size)
        };

        let mut item = div()
            .rounded(px(10.0))
            .bg(if active {
                th.base
            } else {
                gpui::transparent_black()
            })
            .border_1()
            .border_color(if active {
                with_alpha(accent, 0.55)
            } else {
                th.hairline
            })
            .child(
                div()
                    .id(("typo-pop-part", part.index()))
                    .w_full()
                    .px(px(10.0))
                    .py(px(7.0))
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(th.hover_fill))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.review.typo_ui.selected_part != part {
                            app.review.typo_ui.selected_part = part;
                            app.review.typo_ui.font_menu_open = false;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .min_w_0()
                            .child(
                                div()
                                    .size(px(6.0))
                                    .rounded_full()
                                    .flex_none()
                                    .bg(if dot_on {
                                        accent
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .border_1()
                                    .border_color(if dot_on { accent } else { th.card_border }),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(rems(12.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if active { accent_ink } else { th.text })
                                    .child(part.label()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .flex_none()
                            .child(
                                div()
                                    .max_w(th.sz(105.0))
                                    .truncate()
                                    .text_size(rems(11.0 / 16.0))
                                    .text_color(if is_deck && deck_mod {
                                        th.teal_ink
                                    } else {
                                        th.muted
                                    })
                                    .child(font_summary),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .rounded(px(5.0))
                                    .bg(th.surface0)
                                    .text_size(rems(11.0 / 16.0))
                                    .text_color(th.subtext1)
                                    .child(sz_text),
                            ),
                    ),
            );
        if active {
            item = item.child(
                div()
                    .px(px(10.0))
                    .pb(px(10.0))
                    .border_t_1()
                    .border_color(th.hairline)
                    .child(part_editor_controls(
                        app,
                        part,
                        script,
                        deck_scope,
                        study_deck_id,
                        th,
                        cx,
                    )),
            );
        }
        accordion = accordion.child(item);
    }

    let footer = if let Some(did) = deck_scope {
        let has = app.review.typography.has_deck_override(did);
        div()
            .pt(px(8.0))
            .border_t_1()
            .border_color(th.hairline)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                button(
                    "typo-clear-deck",
                    "Clear deck overrides",
                    None,
                    ButtonVariant::Secondary,
                    !has,
                    th,
                )
                .when(has, |b| {
                    b.on_click(cx.listener(move |app, _, _, cx| {
                        app.review.typo_ui.font_menu_open = false;
                        app.mutate_card_typography(|p| p.clear_deck(did), cx);
                        app.push_toast("Cleared deck typography overrides", cx);
                    }))
                }),
            )
            .child(
                button(
                    "typo-open-modal",
                    "All settings…",
                    None,
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.open_card_typography_modal(Some(script), Some(did), cx);
                })),
            )
    } else {
        let modified = app.review.typography.is_script_modified(script);
        div()
            .pt(px(8.0))
            .border_t_1()
            .border_color(th.hairline)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                button(
                    "typo-reset-lang",
                    format!("Reset {}", script.label()),
                    None,
                    ButtonVariant::Ghost,
                    !modified,
                    th,
                )
                .when(modified, |b| {
                    b.on_click(cx.listener(move |app, _, _, cx| {
                        app.review.typo_ui.font_menu_open = false;
                        app.mutate_card_typography(|p| p.reset_script(script), cx);
                        app.push_toast(format!("Reset {} card typography", script.label()), cx);
                    }))
                }),
            )
            .child(
                button(
                    "typo-copy-sizes",
                    "Copy sizes to all",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .tooltip(tip(
                    "Copy scale, question-side boost, and all 6 part sizes to every language (keeps fonts per language)",
                    th.dark,
                ))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.mutate_card_typography(|p| p.copy_sizes_to_all_languages(script), cx);
                    app.push_toast("Copied card sizes to all languages", cx);
                })),
            )
    };

    popover_surface(th)
        .id("study-typo-popover")
        .occlude()
        .absolute()
        .top(th.sz(54.0))
        .right(px(16.0))
        .w(th.sz(368.0))
        .max_w(px(
            (f32::from(window.viewport_size().width) - 32.0).max(240.0)
        ))
        .max_h(px(max_h))
        .overflow_y_scroll()
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(kicker("CARD APPEARANCE", th.muted))
                .child(
                    icon_button("typo-pop-close", Icon::Close, false, None, th).on_click(
                        cx.listener(|app, _, _, cx| {
                            app.review.typo_ui.study_open = false;
                            app.review.typo_ui.font_menu_open = false;
                            cx.notify();
                        }),
                    ),
                ),
        )
        .when_some(study_deck_id, |d, did| {
            let deck_name = app.deck_name(did);
            d.child(scope_bar(app, script, did, is_deck, th, cx))
                .when(is_deck, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(2.0))
                            .text_size(rems(11.0 / 16.0))
                            .text_color(th.muted)
                            .child(div().truncate().child(format!("Overrides for {deck_name}")))
                            .child(format!("Inherits {}", script.label())),
                    )
                })
        })
        .child(scale_and_front_card(app, script, deck_scope, th, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(kicker("CARD PARTS (OR CLICK ON CARD)", th.muted))
                .child(accordion),
        )
        .child(footer)
}

// -----------------------------------------------------------------------
// Surface B: Full Settings / Deck Options Preview Modal
// -----------------------------------------------------------------------

fn ensure_preview_card(
    app: &mut YeduApp,
    script: ScriptKey,
    window: &Window,
    cx: &mut Context<YeduApp>,
) {
    let deck_scope = app.review.typo_ui.deck_scope;
    let selected = app.review.typo_ui.selected_part;
    let look = app.card_look_for(
        Some(script.lang()),
        script.is_traditional(),
        deck_scope,
        Some(selected),
        deck_scope.is_some(),
    );
    let preview_answer = app.review.typo_ui.preview_answer;
    let need_new_card = app.review.typo_ui.preview_script != Some(script)
        || app.review.typo_ui.preview_card.is_none();

    if app.review.typo_ui.preview_card.is_none() {
        let art = app
            .review
            .typo_ui
            .preview_art
            .get_or_insert_with(|| cx.new(|_| Art::default()))
            .clone();
        let card = cx.new(|cx| CardView::new(look.clone(), art, cx));
        let sub = cx.subscribe(&card, |app, _, ev, cx| {
            if let CardEvent::SelectPart(part) = ev {
                app.review.typo_ui.selected_part = *part;
                app.review.typo_ui.font_menu_open = false;
                cx.notify();
            }
        });
        app.review.typo_ui.preview_card = Some(card);
        app.review.typo_ui._preview_sub = Some(sub);
    }

    let modal_w = app.modal_size(
        crate::app::ResizableModal::CARD_TYPOGRAPHY,
        window,
        app.theme().ui_scale,
    )[0];
    let preview_w = (modal_w - 356.0 - 16.0 - 36.0 - 28.0).clamp(220.0, 760.0);

    if let Some(card) = app.review.typo_ui.preview_card.clone() {
        let drawn = need_new_card.then(|| Arc::new(sample_card(script)));
        app.review.typo_ui.preview_script = Some(script);
        card.update(cx, |v, cx| {
            v.set_look(look, cx);
            v.set_width(preview_w * app.theme().ui_scale, cx);
            if let Some(d) = drawn {
                v.show(d, cx);
            }
            if preview_answer {
                v.answer(cx);
            } else {
                // Re-show question side cleanly if switched back to Question
                let d = Arc::new(sample_card(script));
                v.show(d, cx);
            }
        });
    }
}

pub fn render_modal(
    app: &mut YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    app.ensure_card_typography_loaded();
    let script = app.review.typo_ui.script;
    let deck_scope = app.review.typo_ui.deck_scope;
    let is_deck = deck_scope.is_some();
    let selected = app.review.typo_ui.selected_part;
    let preview_answer = app.review.typo_ui.preview_answer;
    ensure_preview_card(app, script, window, cx);

    let chain = app.deck_chain(deck_scope);
    let resolved = app.review.typography.resolve(script, &chain);
    let (accent, accent_ink) = if is_deck {
        (th.teal, th.teal_ink)
    } else {
        (th.mauve, th.mauve_ink)
    };

    // Language selector pills (filtered to scripts of visible languages + existing decks + active script)
    let deck_langs: Vec<Lang> = app
        .review
        .summary
        .as_ref()
        .map(|s| s.decks.iter().filter_map(|d| d.lang).collect())
        .unwrap_or_default();
    let vis_langs = app.visible_languages(&deck_langs);
    let visible_scripts: Vec<ScriptKey> = ScriptKey::ALL
        .into_iter()
        .filter(|&sk| {
            sk == script
                || match sk {
                    ScriptKey::ZhHans | ScriptKey::ZhHant => vis_langs.contains(&Lang::Zh),
                    ScriptKey::Ja => vis_langs.contains(&Lang::Ja),
                    ScriptKey::Ko => vis_langs.contains(&Lang::Ko),
                    ScriptKey::Latin => vis_langs
                        .iter()
                        .any(|l| matches!(l, Lang::En | Lang::De | Lang::Fr | Lang::Es | Lang::Id)),
                }
        })
        .collect();
    let mut lang_bar = div().flex().flex_wrap().items_center().gap(px(6.0));
    for (i, sk) in visible_scripts.into_iter().enumerate() {
        let on = sk == script;
        let mod_dot = app.review.typography.is_script_modified(sk);
        lang_bar = lang_bar.child(
            div()
                .id(("typo-modal-lang", i))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(8.0))
                .bg(if on {
                    with_alpha(th.mauve, if th.dark { 0.20 } else { 0.13 })
                } else {
                    th.mantle
                })
                .border_1()
                .border_color(if on { th.mauve } else { th.card_border })
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(th.surface0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .text_size(rems(12.0 / 16.0))
                .font_weight(if on {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if on { th.mauve_ink } else { th.subtext1 })
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.review.typo_ui.script = sk;
                    app.review.typo_ui.deck_scope = None;
                    app.review.typo_ui.font_menu_open = false;
                    app.review.typo_ui.deck_menu_open = false;
                    cx.notify();
                }))
                .when(mod_dot, |d| {
                    d.child(div().size(px(5.0)).rounded_full().bg(th.mauve))
                })
                .child(sk.label()),
        );
    }

    // Scope selector dropdown (All <Lang> decks vs specific deck override)
    let decks: Vec<DeckRow> = app
        .review
        .summary
        .as_ref()
        .map(|s| s.decks.clone())
        .unwrap_or_default();
    let scope_label = match deck_scope {
        None => format!("All {} decks (language default)", script.label()),
        Some(did) => {
            let name = app.deck_name(did);
            let cnt = app.review.typography.deck_override_count(did);
            if cnt > 0 {
                format!("Deck · {name} ({cnt} custom)")
            } else {
                format!("Deck · {name}")
            }
        }
    };
    let deck_open = app.review.typo_ui.deck_menu_open;
    let scope_picker = div()
        .relative()
        .child(
            div()
                .id("typo-modal-scope")
                .h(th.sz(30.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .bg(if is_deck {
                    with_alpha(th.teal, if th.dark { 0.16 } else { 0.11 })
                } else {
                    th.mantle
                })
                .border_1()
                .border_color(if is_deck || deck_open {
                    accent
                } else {
                    th.card_border
                })
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(th.surface0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(rems(12.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if is_deck { th.teal_ink } else { th.text })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|app, _, _, cx| {
                    app.review.typo_ui.deck_menu_open = !app.review.typo_ui.deck_menu_open;
                    cx.notify();
                }))
                .child(icon(
                    Icon::Decks,
                    13.0,
                    false,
                    if is_deck { th.teal_ink } else { th.muted },
                ))
                .child(div().max_w(th.sz(240.0)).truncate().child(scope_label))
                .child(icon(Icon::Expand, 10.0, false, th.muted)),
        )
        .when(deck_open, |d| {
            let mut m = popover_surface(th)
                .id("typo-modal-scope-menu")
                .absolute()
                .top(th.sz(34.0))
                .left_0()
                .w(th.sz(290.0))
                .max_h(th.sz(260.0))
                .overflow_y_scroll()
                .occlude()
                .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    app.review.typo_ui.deck_menu_open = false;
                    cx.notify();
                }))
                .child(
                    menu_row_trailing(
                        "typo-scope-all",
                        format!("All {} decks (language default)", script.label()),
                        None,
                        (!is_deck).then_some(Icon::Confirm),
                        th,
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.review.typo_ui.deck_scope = None;
                        app.review.typo_ui.deck_menu_open = false;
                        app.review.typo_ui.font_menu_open = false;
                        cx.notify();
                    })),
                );
            if !decks.is_empty() {
                m = m.child(divider_h(th));
                for dr in &decks {
                    let did = dr.id;
                    let cnt = app.review.typography.deck_override_count(did);
                    let row_lbl = if cnt > 0 {
                        format!("{} ({cnt} custom)", dr.name)
                    } else {
                        dr.name.clone()
                    };
                    let on = deck_scope == Some(did);
                    let d_lang = dr.lang;
                    m = m.child(
                        menu_row_trailing(
                            ("typo-scope-deck-row", did as usize),
                            row_lbl,
                            None,
                            on.then_some(Icon::Confirm),
                            th,
                        )
                        .pl(th.sz(10.0 + 12.0 * dr.depth.min(5) as f32))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(l) = d_lang {
                                app.review.typo_ui.script = ScriptKey::of(Some(l), false);
                            }
                            app.review.typo_ui.deck_scope = Some(did);
                            app.review.typo_ui.deck_menu_open = false;
                            app.review.typo_ui.font_menu_open = false;
                            cx.notify();
                        })),
                    );
                }
            }
            d.child(deferred(m).with_priority(4))
        });

    // Left column: Question / Answer toggle + Live Preview CardView
    let side_toggle = segmented_track(th)
        .child(
            segmented_item("typo-prev-q", "Question", !preview_answer, th).on_click(cx.listener(
                |app, _, _, cx| {
                    app.review.typo_ui.preview_answer = false;
                    cx.notify();
                },
            )),
        )
        .child(
            segmented_item("typo-prev-a", "Answer", preview_answer, th).on_click(cx.listener(
                |app, _, _, cx| {
                    app.review.typo_ui.preview_answer = true;
                    cx.notify();
                },
            )),
        );

    let left_col = div()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .h_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(kicker("LIVE PREVIEW · CLICK ANY PART TO EDIT", th.muted))
                .child(side_toggle),
        )
        .child(
            div()
                .id("typo-preview-stage")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .p(px(14.0))
                .rounded(px(14.0))
                .bg(th.mantle)
                .border_1()
                .border_color(th.hairline)
                .child(
                    div()
                        .w_full()
                        .min_h_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .children(app.review.typo_ui.preview_card.clone()),
                ),
        );

    // Right column: Scale/front + compact 2x3 part selector grid + active part editor
    let mut part_grid = div().w_full().flex().flex_col().gap(px(5.0));
    for pair in CardPart::ALL.chunks(2) {
        let mut row = div().w_full().flex().gap(px(5.0));
        for &part in pair {
            let active = selected == part;
            let deck_mod = deck_scope
                .and_then(|id| app.review.typography.deck_scope(id))
                .and_then(|s| s.part(part))
                .is_some();
            let lang_mod = app
                .review
                .typography
                .script_scope(script)
                .and_then(|s| s.part(part))
                .is_some();
            let dot_on = if is_deck { deck_mod } else { lang_mod };
            let r_part = resolved.part(part);
            let font_summary = if is_deck && !deck_mod {
                "Inherited".to_owned()
            } else {
                font_choice_short_label(app, &r_part.font, script)
            };
            let sz_text = if (r_part.size - r_part.size.round()).abs() < 0.05 {
                format!("{}px", r_part.size.round() as i32)
            } else {
                format!("{:.1}px", r_part.size)
            };

            row = row.child(
                div()
                    .id(("typo-modal-part", part.index()))
                    .flex_1()
                    .min_w_0()
                    .px(px(9.0))
                    .py(px(6.0))
                    .rounded(px(9.0))
                    .bg(if active {
                        with_alpha(accent, if th.dark { 0.16 } else { 0.10 })
                    } else {
                        th.mantle
                    })
                    .border_1()
                    .border_color(if active { accent } else { th.hairline })
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(th.hover_fill))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.review.typo_ui.selected_part != part {
                            app.review.typo_ui.selected_part = part;
                            app.review.typo_ui.font_menu_open = false;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .min_w_0()
                                    .when(dot_on, |d| {
                                        d.child(
                                            div()
                                                .size(px(5.0))
                                                .rounded_full()
                                                .flex_none()
                                                .bg(accent),
                                        )
                                    })
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(rems(12.0 / 16.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(if active { accent_ink } else { th.text })
                                            .child(part.short_label()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(rems(10.5 / 16.0))
                                    .text_color(th.muted)
                                    .child(sz_text),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(rems(10.5 / 16.0))
                            .text_color(if is_deck && deck_mod {
                                th.teal_ink
                            } else {
                                th.muted
                            })
                            .child(font_summary),
                    ),
            );
        }
        part_grid = part_grid.child(row);
    }

    let right_col = div()
        .id("typo-controls-scroll")
        .w(th.sz(356.0))
        .flex_none()
        .min_h_0()
        .h_full()
        .overflow_y_scroll()
        .pr(px(2.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(scale_and_front_card(app, script, deck_scope, th, cx))
        .child(part_grid)
        .child(
            div()
                .p(px(12.0))
                .rounded(px(12.0))
                .bg(th.mantle)
                .border_1()
                .border_color(with_alpha(accent, 0.55))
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
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(rems(13.0 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(accent_ink)
                                        .child(selected.label()),
                                )
                                .child(
                                    div()
                                        .text_size(rems(10.5 / 16.0))
                                        .text_color(th.muted)
                                        .child(selected.description()),
                                ),
                        )
                        .when(is_deck, |d| {
                            let overridden = deck_scope
                                .and_then(|id| app.review.typography.deck_scope(id))
                                .and_then(|s| s.part(selected))
                                .is_some();
                            d.child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(with_alpha(th.teal, if th.dark { 0.16 } else { 0.11 }))
                                    .text_size(rems(10.0 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.teal_ink)
                                    .child(if overridden {
                                        "Deck override"
                                    } else {
                                        "Inherited"
                                    }),
                            )
                        }),
                )
                .child(part_editor_controls(
                    app, selected, script, deck_scope, None, th, cx,
                )),
        );

    let body = div()
        .id("typo-modal-body")
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .pb(px(10.0))
                .border_b_1()
                .border_color(th.hairline)
                .child(lang_bar)
                .child(scope_picker),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .gap(px(16.0))
                .child(left_col)
                .child(right_col),
        )
        .into_any_element();

    let footer = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(if let Some(did) = deck_scope {
            let has = app.review.typography.has_deck_override(did);
            div().flex().flex_wrap().items_center().gap(px(8.0)).child(
                button(
                    "typo-modal-clear-deck",
                    "Clear deck overrides",
                    None,
                    ButtonVariant::Secondary,
                    !has,
                    th,
                )
                .when(has, |b| {
                    b.on_click(cx.listener(move |app, _, _, cx| {
                        app.review.typo_ui.font_menu_open = false;
                        app.mutate_card_typography(|p| p.clear_deck(did), cx);
                        app.push_toast("Cleared deck typography overrides", cx);
                    }))
                }),
            )
        } else {
            let modified = app.review.typography.is_script_modified(script);
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    button(
                        "typo-modal-reset-lang",
                        format!("Reset {}", script.label()),
                        None,
                        ButtonVariant::Secondary,
                        !modified,
                        th,
                    )
                    .when(modified, |b| {
                        b.on_click(cx.listener(move |app, _, _, cx| {
                            app.review.typo_ui.font_menu_open = false;
                            app.mutate_card_typography(|p| p.reset_script(script), cx);
                            app.push_toast(format!("Reset {} card typography", script.label()), cx);
                        }))
                    }),
                )
                .child(
                    button(
                        "typo-modal-copy-sizes",
                        "Copy sizes to all languages",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.mutate_card_typography(|p| p.copy_sizes_to_all_languages(script), cx);
                        app.push_toast("Copied card sizes to all languages", cx);
                    })),
                )
        })
        .child(
            button(
                "typo-modal-done",
                "Done",
                None,
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| {
                app.close_active_modal(None, cx);
            })),
        )
        .into_any_element();

    let close_btn = icon_button("typo-modal-close", Icon::Close, false, None, th)
        .on_click(cx.listener(|app, _, _, cx| {
            app.close_active_modal(None, cx);
        }))
        .into_any_element();

    let badge = div()
        .px(px(7.0))
        .py(px(2.0))
        .rounded_full()
        .bg(th.surface0)
        .text_size(rems(10.5 / 16.0))
        .font_family(FONT_UI)
        .text_color(th.muted)
        .child("Per device")
        .into_any_element();

    let [modal_w, modal_h] = app.modal_size(
        crate::app::ResizableModal::CARD_TYPOGRAPHY,
        window,
        th.ui_scale,
    );
    modal_frame(
        modal_w,
        Some(modal_h),
        "Card fonts & sizes",
        Some(badge),
        close_btn,
        body,
        Some(footer),
        th,
    )
}
