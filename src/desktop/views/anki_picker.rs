use crate::app::YeduApp;
use crate::components::{ButtonVariant, button, icon_button, popover_surface, text_input, tip};
use crate::dict_popup::AnkiCardProfile;
use crate::icons::{Icon, icon};
use crate::text_input::TextInput;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Context, CursorStyle, Div, Entity, FontWeight, KeyDownEvent, ScrollStrategy, Stateful,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

pub enum AnkiSchema {
    Empty,
    Loading,
    Ready {
        decks: Vec<String>,
        models: Vec<String>,
    },
    Failed(String),
}

#[derive(Clone, Copy)]
pub enum Choice {
    Deck,
    Model,
}

impl Choice {
    fn selected(self, profile: &AnkiCardProfile) -> &str {
        match self {
            Self::Deck => &profile.deck,
            Self::Model => &profile.model,
        }
    }

    fn items(self, schema: &AnkiSchema) -> &[String] {
        match schema {
            AnkiSchema::Ready { decks, models } => match self {
                Self::Deck => decks,
                Self::Model => models,
            },
            _ => &[],
        }
    }

    pub fn field(self, app: &YeduApp, th: &YeduTheme, cx: &Context<YeduApp>) -> Div {
        let ko = app.anki_card_korean;
        let selected = self.selected(app.dict_engine.config.anki.profile(ko));
        let (label, placeholder) = match self {
            Self::Deck => ("Destination deck", "Choose a deck…"),
            Self::Model => ("Note type", "Choose a note type…"),
        };
        let value = match (self, &app.anki_pending_model[ko as usize]) {
            (Self::Model, Some(name)) => format!("Loading {name}…"),
            _ if selected.is_empty() => placeholder.to_owned(),
            _ => selected.to_owned(),
        };
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .child(
                div()
                    .text_size(th.sz(12.0))
                    .text_color(th.subtext1)
                    .child(label),
            )
            .child(
                div()
                    .id(("ac-select", self as usize))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(th.sz(32.0))
                    .px(px(10.0))
                    .rounded(px(8.0))
                    .bg(th.crust)
                    .border_1()
                    .border_color(th.card_border)
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.border_color(th.mauve))
                    .tooltip(tip(value.clone(), th.dark))
                    .on_click(
                        cx.listener(move |app, _, win, cx| AnkiPicker::open(app, self, win, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(th.sz(13.0))
                            .text_color(if selected.is_empty() {
                                th.mauve_ink
                            } else {
                                th.text
                            })
                            .child(value),
                    )
                    .child(icon(Icon::CaretDown, 14.0, false, th.subtext1)),
            )
    }
}

pub struct AnkiPicker {
    kind: Choice,
    input: Entity<TextInput>,
    scroll: UniformListScrollHandle,
    matches: Vec<usize>,
    cursor: usize,
}

fn filter_indices(items: &[String], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| query.is_empty() || item.to_lowercase().contains(&query))
        .map(|(i, _)| i)
        .collect()
}

impl AnkiPicker {
    fn open(app: &mut YeduApp, kind: Choice, window: &mut Window, cx: &mut Context<YeduApp>) {
        let parent = cx.entity().downgrade();
        let placeholder = match kind {
            Choice::Deck => "Search decks…",
            Choice::Model => "Search note types…",
        };
        let input = cx.new(|cx| {
            TextInput::new(placeholder, Some(Icon::MagnifyingGlass), cx).on_change(
                move |query, _, cx| {
                    let _ = parent.update(cx, |app, cx| {
                        if let Some(picker) = &mut app.anki_picker {
                            picker.filter(&app.anki_schema, query, "");
                            cx.notify();
                        }
                    });
                },
            )
        });
        input.read(cx).focus(window);
        let mut picker = Self {
            kind,
            input,
            scroll: UniformListScrollHandle::new(),
            matches: Vec::new(),
            cursor: 0,
        };
        picker.refresh(
            &app.anki_schema,
            app.dict_engine.config.anki.profile(app.anki_card_korean),
            cx,
        );
        app.anki_picker = Some(picker);
        if !matches!(app.anki_schema, AnkiSchema::Ready { .. }) {
            app.fetch_anki_connect_lists(cx);
        }
        cx.notify();
    }

    pub fn refresh(&mut self, schema: &AnkiSchema, profile: &AnkiCardProfile, cx: &gpui::App) {
        let query = self.input.read(cx).value.as_str();
        let selected = if query.is_empty() {
            self.kind.selected(profile)
        } else {
            ""
        };
        self.filter(schema, query, selected);
    }

    fn filter(&mut self, schema: &AnkiSchema, query: &str, selected: &str) {
        let items = self.kind.items(schema);
        self.matches = filter_indices(items, query);
        self.cursor = self
            .matches
            .iter()
            .position(|&i| items[i] == selected)
            .unwrap_or(0);
        if !self.matches.is_empty() {
            self.scroll
                .scroll_to_item_strict(self.cursor, ScrollStrategy::Center);
        }
    }

    fn close(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) {
        app.anki_picker = None;
        app.focus_handle.focus(window);
        cx.notify();
    }

    fn choose(app: &mut YeduApp, row: usize, window: &mut Window, cx: &mut Context<YeduApp>) {
        let Some(picker) = &app.anki_picker else {
            return;
        };
        let Some(&idx) = picker.matches.get(row) else {
            return;
        };
        let kind = picker.kind;
        let value = kind.items(&app.anki_schema)[idx].clone();
        Self::close(app, window, cx);
        match kind {
            Choice::Deck => {
                app.dict_engine
                    .config
                    .anki
                    .profile_mut(app.anki_card_korean)
                    .deck = value;
                app.dict_engine.save_config();
                app.invalidate_popup_anki_cache();
            }
            Choice::Model => app.select_anki_card_model(value, cx),
        }
    }

    fn key_down(
        app: &mut YeduApp,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<YeduApp>,
    ) {
        let Some(picker) = &mut app.anki_picker else {
            return;
        };
        if picker.input.read(cx).is_composing() {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => Self::close(app, window, cx),
            "enter" => {
                let row = picker.cursor;
                Self::choose(app, row, window, cx);
            }
            key @ ("up" | "down") if !picker.matches.is_empty() => {
                picker.cursor = if key == "up" {
                    picker.cursor.saturating_sub(1)
                } else {
                    (picker.cursor + 1).min(picker.matches.len() - 1)
                };
                picker
                    .scroll
                    .scroll_to_item(picker.cursor, ScrollStrategy::Center);
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub fn render(
        &self,
        app: &YeduApp,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<YeduApp>,
    ) -> Stateful<Div> {
        let title = match self.kind {
            Choice::Deck => "Destination deck",
            Choice::Model => "Note type",
        };
        let count = self.matches.len();
        let total = self.kind.items(&app.anki_schema).len();
        let body = if count == 0 {
            let (msg, retry) = match &app.anki_schema {
                AnkiSchema::Failed(err) => (format!("AnkiConnect: {err}"), true),
                AnkiSchema::Ready { .. } if total == 0 => {
                    ("Anki returned an empty list.".to_owned(), true)
                }
                AnkiSchema::Ready { .. } => ("No matches".to_owned(), false),
                _ => ("Loading from Anki…".to_owned(), false),
            };
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .text_size(th.sz(13.0))
                .text_color(th.subtext1)
                .child(msg)
                .when(retry, |d| {
                    d.child(
                        button(
                            "ac-retry",
                            "Retry",
                            Some(Icon::ArrowClockwise),
                            ButtonVariant::Secondary,
                            false,
                            th,
                        )
                        .on_click(cx.listener(|app, _, _, cx| app.fetch_anki_connect_lists(cx))),
                    )
                })
                .into_any_element()
        } else {
            let th = *th;
            uniform_list(
                "ac-results",
                count,
                cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                    let Some(picker) = &app.anki_picker else {
                        return Vec::new();
                    };
                    let items = picker.kind.items(&app.anki_schema);
                    let current = picker
                        .kind
                        .selected(app.dict_engine.config.anki.profile(app.anki_card_korean));
                    range
                        .map(|row| {
                            let name = &items[picker.matches[row]];
                            let selected = name == current;
                            div()
                                .id(("ac-result", row))
                                .w_full()
                                .h(th.sz(32.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .px(px(10.0))
                                .rounded(px(6.0))
                                .cursor(CursorStyle::PointingHand)
                                .when(row == picker.cursor, |d| d.bg(with_alpha(th.mauve, 0.16)))
                                .hover(move |s| s.bg(th.hover_fill))
                                .tooltip(tip(name.clone(), th.dark))
                                .on_click(cx.listener(move |app, _, win, cx| {
                                    Self::choose(app, row, win, cx)
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(th.sz(13.0))
                                        .text_color(if selected { th.mauve_ink } else { th.text })
                                        .child(name.clone()),
                                )
                                .when(selected, |d| {
                                    d.child(icon(Icon::Check, 15.0, true, th.mauve_ink))
                                })
                        })
                        .collect()
                }),
            )
            .track_scroll(self.scroll.clone())
            .size_full()
            .into_any_element()
        };

        div()
            .id("ac-picker-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .bg(th.scrim)
            .flex()
            .items_center()
            .justify_center()
            .p(px(16.0))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|app, _, win, cx| {
                cx.stop_propagation();
                Self::close(app, win, cx);
            }))
            .child(
                popover_surface(th)
                    .id("ac-picker")
                    .w(th.sz(560.0))
                    .max_w_full()
                    .max_h_full()
                    .p(px(14.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .on_key_down(cx.listener(Self::key_down))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .text_size(th.sz(14.0))
                                    .child(title),
                            )
                            .when(total > 0, |d| {
                                d.child(
                                    div()
                                        .text_size(th.sz(12.0))
                                        .text_color(th.muted)
                                        .child(format!("{count} of {total}")),
                                )
                            })
                            .child(
                                icon_button("ac-picker-close", Icon::X, false, None, th).on_click(
                                    cx.listener(|app, _, win, cx| Self::close(app, win, cx)),
                                ),
                            ),
                    )
                    .child(text_input(&self.input, th, window, cx))
                    .child(div().min_h_0().h(th.sz(288.0)).child(body)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_includes_late_nested_decks_and_non_latin_names() {
        let mut decks: Vec<_> = (0..163).map(|i| format!("Archive::{i}")).collect();
        decks.push("Study::中文::课本".into());
        assert_eq!(filter_indices(&decks, "").len(), 164);
        assert_eq!(filter_indices(&decks, "  STUDY::中文 "), [163]);
        assert_eq!(filter_indices(&decks, "课本"), [163]);
        assert!(filter_indices(&decks, "missing").is_empty());
    }
}
