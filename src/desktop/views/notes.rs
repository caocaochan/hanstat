//! Vocabulary › Notes & passages: the saved passages and notes of every book
//! in one language, grouped by book.

use crate::app::{Route, YeduApp};
use crate::components::{
    ButtonVariant, button, card, icon_button, kicker, text_input, tip, toggle_switch,
};
use crate::icons::{Icon, icon};
use crate::reader_state::SavedItem;
use crate::store::BookRow;
use crate::text_input::TextInput;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{Context, CursorStyle, Div, Entity, FontWeight, Window, div, prelude::*, px};
use hanstat::anki;
use hanstat::reading_stats as rs;
use hanstat_reading_core::lang::Lang;
use std::collections::HashMap;

/// Entries drawn at first, and added by each “Show more”.
const PAGE: usize = 60;

pub struct NotesPage {
    search: Entity<TextInput>,
    note: Entity<TextInput>,
    /// Leaves out passages without a note.
    noted_only: bool,
    /// The book and entry whose note is being written.
    pub editing: Option<(String, String)>,
    /// The book and entry awaiting delete confirmation.
    pub confirm_delete: Option<(String, String)>,
    shown: usize,
}

impl NotesPage {
    pub fn new(cx: &mut Context<YeduApp>) -> Self {
        let parent = cx.entity().downgrade();
        let search = cx.new(|cx| {
            TextInput::new("Search notes, passages and books…", Some(Icon::Find), cx).on_change(
                move |_, _, cx| {
                    let _ = parent.update(cx, |app, cx| {
                        app.notes.shown = PAGE;
                        cx.notify();
                    });
                },
            )
        });
        let parent = cx.entity().downgrade();
        let note = cx.new(|cx| {
            TextInput::new("Add a private note…", None, cx).on_change(move |_, _, cx| {
                let _ = parent.update(cx, |_, cx| cx.notify());
            })
        });
        Self {
            search,
            note,
            noted_only: false,
            editing: None,
            confirm_delete: None,
            shown: PAGE,
        }
    }

    /// Back to the top of the list, with no note being written or deleted.
    pub fn reset(&mut self) {
        self.editing = None;
        self.confirm_delete = None;
        self.shown = PAGE;
    }
}

struct Entry {
    item: SavedItem,
    chapter: String,
    bookmark: bool,
}

struct Query {
    lower: String,
    /// The words with Traditional and Simplified made one (Chinese only).
    folded: Option<String>,
}

impl Query {
    fn new(text: &str, chinese: bool) -> Self {
        let lower = text.trim().to_lowercase();
        let folded = (chinese && !lower.is_empty()).then(|| anki::fold(&lower, true));
        Self { lower, folded }
    }

    fn finds(&self, text: &str) -> bool {
        if self.lower.is_empty() {
            return true;
        }
        let text = text.to_lowercase();
        text.contains(&self.lower)
            || self
                .folded
                .as_ref()
                .is_some_and(|q| anki::fold(&text, true).contains(q))
    }
}

/// The entries to show: books by their latest entry, and in each book the
/// latest first. A bookmark without a note only marks a place, so it is left out.
fn collect<'a>(
    books: impl Iterator<Item = (&'a str, &'a str)>,
    passages: &HashMap<String, Vec<SavedItem>>,
    bookmarks: &HashMap<String, Vec<SavedItem>>,
    chapter: impl Fn(&str, &SavedItem) -> String,
    query: &Query,
    noted_only: bool,
) -> Vec<(String, String, Vec<Entry>)> {
    let mut out: Vec<(String, String, Vec<Entry>)> = Vec::new();
    for (id, title) in books {
        let book_found = !query.lower.is_empty() && query.finds(title);
        let of = |map: &HashMap<String, Vec<SavedItem>>, bookmark: bool| {
            map.get(id)
                .into_iter()
                .flatten()
                .filter(|i| !(noted_only || bookmark) || !i.note.trim().is_empty())
                .map(|i| Entry {
                    chapter: chapter(id, i),
                    item: i.clone(),
                    bookmark,
                })
                .filter(|e| {
                    book_found
                        || query.finds(&e.item.note)
                        || query.finds(&e.item.excerpt)
                        || query.finds(&e.chapter)
                })
                .collect::<Vec<_>>()
        };
        let mut entries = of(passages, false);
        entries.extend(of(bookmarks, true));
        if entries.is_empty() {
            continue;
        }
        entries.sort_by_key(|e| std::cmp::Reverse(e.item.updated_at));
        out.push((id.to_owned(), title.to_owned(), entries));
    }
    out.sort_by_key(|(_, _, e)| std::cmp::Reverse(e[0].item.updated_at));
    out
}

fn day(ms: u64) -> String {
    match i64::try_from(ms) {
        Ok(ms) if ms > 0 => rs::local(ms).strftime("%Y-%m-%d").to_string(),
        _ => String::new(),
    }
}

impl YeduApp {
    /// Show a saved entry in its book. The reading place stays where it was:
    /// the reader offers the way back to it.
    pub fn open_saved_entry(
        &mut self,
        book: String,
        chapter: usize,
        start: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_active_modal(Some(window), cx);
        self.active_modal = None;
        self.focus_handle.focus(window);
        let here = self.route == Route::Reader
            && self.store.open_book.as_ref().is_some_and(|b| b.id == book);
        if here {
            return self.jump_to_saved_entry(chapter, start, cx);
        }
        self.open_book_in_reader(&book, cx);
        let generation = self.book_open_gen;
        cx.spawn(async move |this, cx| {
            // The book is read in the background; its first page must be up
            // before the place to return to is known.
            for _ in 0..200 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(50))
                    .await;
                let done = this.update(cx, |app, cx| {
                    if generation != app.book_open_gen {
                        return true;
                    }
                    let ready = app.route == Route::Reader
                        && app.store.open_book.as_ref().is_some_and(|b| b.id == book);
                    if ready {
                        app.jump_to_saved_entry(chapter, start, cx);
                    }
                    ready
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }

    fn jump_to_saved_entry(&mut self, chapter: usize, start: u32, cx: &mut Context<Self>) {
        let chapters = self
            .store
            .open_book
            .as_ref()
            .map_or(0, |b| b.chapters.len());
        if chapter >= chapters {
            return self.push_toast("This passage is no longer in the book", cx);
        }
        self.jump_to_saved_item(chapter, start, true, cx);
    }

    fn save_entry_note(&mut self, cx: &mut Context<Self>) {
        let Some((book, item)) = self.notes.editing.take() else {
            return;
        };
        let note = self.notes.note.read(cx).value.clone();
        if self.bookmarks.update_note(&book, &item, note) {
            self.trigger_dropbox_sync_soon(cx);
            self.push_toast("Saved private note", cx);
        }
        cx.notify();
    }

    /// A note being written stays, for “Cancel”.
    fn request_delete_note_entry(&mut self, book: String, item: String, cx: &mut Context<Self>) {
        self.notes.confirm_delete = Some((book, item));
        cx.notify();
    }

    fn clear_note_entry_note(&mut self, book: String, item: String, cx: &mut Context<Self>) {
        if self.bookmarks.update_note(&book, &item, String::new()) {
            self.trigger_dropbox_sync_soon(cx);
            self.push_toast("Cleared bookmark note", cx);
        }
        if self.notes.confirm_delete.as_ref() == Some(&(book.clone(), item.clone())) {
            self.notes.confirm_delete = None;
        }
        if self.notes.editing.as_ref() == Some(&(book, item)) {
            self.notes.editing = None;
        }
        cx.notify();
    }

    fn confirm_delete_note_entry(
        &mut self,
        book: String,
        item: String,
        bookmark: bool,
        cx: &mut Context<Self>,
    ) {
        let removed = if bookmark {
            self.bookmarks.remove_bookmark_by_id(&book, &item)
        } else {
            self.bookmarks.remove_passage_by_id(&book, &item)
        };
        if self.notes.confirm_delete.as_ref() == Some(&(book.clone(), item.clone())) {
            self.notes.confirm_delete = None;
        }
        if self.notes.editing.as_ref() == Some(&(book.clone(), item.clone())) {
            self.notes.editing = None;
        }
        if self
            .reader_note_editor
            .as_ref()
            .is_some_and(|e| e.book_id == book && e.item_id == item)
        {
            self.reader_note_editor = None;
        }
        if self
            .reader_delete_confirm
            .as_ref()
            .is_some_and(|d| d.book_id == book && d.item_id == item)
        {
            self.reader_delete_confirm = None;
        }
        if removed {
            self.trigger_dropbox_sync_soon(cx);
            self.push_toast(
                if bookmark {
                    "Deleted bookmark"
                } else {
                    "Deleted saved passage"
                },
                cx,
            );
        }
        cx.notify();
    }
}

pub fn render(
    app: &YeduApp,
    lang: Lang,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let state = &app.notes;
    let query = Query::new(&state.search.read(cx).value, lang.is_zh());
    let open = app.store.open_book.as_ref();
    // Titles of chapters are known while the book is open.
    let chapter = |book: &str, item: &SavedItem| {
        open.filter(|b| b.id == book)
            .and_then(|b| b.chapters.get(item.chapter))
            .map_or_else(|| item.chapter_label.clone(), |c| c.label.clone())
    };
    let in_lang = |b: &&BookRow| b.lang == lang;
    let books = collect(
        app.store
            .books
            .iter()
            .filter(in_lang)
            .map(|b| (b.id.as_str(), b.title.as_str())),
        &app.bookmarks.passages,
        &app.bookmarks.bookmarks,
        chapter,
        &query,
        state.noted_only,
    );
    let total: usize = books.iter().map(|(_, _, e)| e.len()).sum();

    let mut page = card(th)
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
                .child(kicker(format!("NOTES & PASSAGES ({total})"), th.muted))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(th.sz(12.0))
                        .text_color(th.subtext1)
                        .child("Only with a note")
                        .child(
                            toggle_switch("notes-noted-only", state.noted_only, th).on_click(
                                cx.listener(|app, _, _, cx| {
                                    app.notes.noted_only = !app.notes.noted_only;
                                    app.notes.shown = PAGE;
                                    cx.notify();
                                }),
                            ),
                        ),
                ),
        )
        .child(text_input(&state.search, th, window, cx));

    if total == 0 {
        let (title, subtitle) = if query.lower.is_empty() && !state.noted_only {
            (
                "No notes or passages yet",
                "Right-click a passage in the Reader to save it or add a note.",
            )
        } else {
            (
                "No matching notes",
                "No notes or passages match your filter.",
            )
        };
        return page.child(
            div()
                .w_full()
                .py(px(28.0))
                .px(px(16.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(th.sz(40.0))
                        .h(th.sz(40.0))
                        .rounded(px(11.0))
                        .bg(with_alpha(th.mauve, if th.dark { 0.14 } else { 0.10 }))
                        .border_1()
                        .border_color(with_alpha(th.mauve, if th.dark { 0.28 } else { 0.22 }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::Notes, 20.0, false, th.mauve_ink)),
                )
                .child(
                    div()
                        .text_size(th.sz(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child(title),
                )
                .child(
                    div()
                        .max_w(th.sz(420.0))
                        .text_center()
                        .text_size(th.sz(12.5))
                        .text_color(th.muted)
                        .child(subtitle),
                ),
        );
    }

    let mut n = 0;
    for (book, title, entries) in &books {
        if n >= state.shown {
            break;
        }
        page = page.child(
            div()
                .pt(px(6.0))
                .text_size(th.sz(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.text)
                .child(title.clone()),
        );
        for entry in entries.iter().take(state.shown - n) {
            page = page.child(row(app, n, book, entry, th, window, cx));
            n += 1;
        }
    }
    page.when(total > n, |d| {
        d.child(
            button(
                "notes-more",
                format!("Show more ({} left)", total - n),
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| {
                app.notes.shown += PAGE;
                cx.notify();
            })),
        )
    })
}

fn row(
    app: &YeduApp,
    n: usize,
    book: &str,
    entry: &Entry,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let item = &entry.item;
    let key = (book.to_owned(), item.id.clone());
    let confirming = app.notes.confirm_delete.as_ref() == Some(&key);
    let editing = !confirming && app.notes.editing.as_ref() == Some(&key);
    let noted = !item.note.trim().is_empty();
    let is_bookmark = entry.bookmark;
    let place = [
        entry.chapter.clone(),
        if is_bookmark {
            "Bookmark".to_owned()
        } else {
            String::new()
        },
        day(item.updated_at),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let (open_book, chapter, start) = (book.to_owned(), item.chapter, item.start);
    let (hover, note) = (th.hover_fill, item.note.clone());
    let del_key_row = key.clone();
    let del_key_edit = key.clone();
    let confirm_key = key.clone();
    let clear_key = key.clone();
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(th.mantle)
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(8.0))
                .child(
                    div()
                        .id(("notes-open", n))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .px(px(4.0))
                        .rounded(px(6.0))
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(hover))
                        .tooltip(tip("Open in the Reader", th.dark))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.open_saved_entry(open_book.clone(), chapter, start, window, cx);
                        }))
                        .child(
                            div()
                                .text_size(th.sz(11.0))
                                .text_color(th.muted)
                                .child(place),
                        )
                        .when(!item.excerpt.trim().is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(th.sz(14.0))
                                    .text_color(th.text)
                                    .line_clamp(4)
                                    .child(item.excerpt.replace('\n', " ")),
                            )
                        }),
                )
                .when(!editing && !confirming, |d| {
                    let card_book = book.to_owned();
                    let card_text = item.excerpt.clone();
                    let card_note = item.note.clone();
                    let card_ch = item.chapter;
                    let card_off = item.start;
                    d.when(
                        app.store.settings.review
                            && (!card_text.trim().is_empty() || !card_note.trim().is_empty()),
                        |row| {
                            row.child(
                                icon_button(("notes-card", n), Icon::AddCard, false, None, th)
                                    .tooltip(tip("Make a card", th.dark))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        let lang = app
                                            .store
                                            .books
                                            .iter()
                                            .find(|b| b.id == card_book)
                                            .map(|b| b.lang);
                                        let passage = if card_text.trim().is_empty() {
                                            card_note.clone()
                                        } else {
                                            card_text.clone()
                                        };
                                        let src = hanstat_review::store::Source {
                                            book: card_book.clone(),
                                            chapter: card_ch as u32,
                                            offset: card_off as u64,
                                            sentence: passage.clone(),
                                        };
                                        app.new_passage_card(passage, lang, Some(src), cx);
                                    })),
                            )
                        },
                    )
                    .child(
                        icon_button(("notes-edit", n), Icon::Edit, false, None, th)
                            .tooltip(tip(if noted { "Edit note" } else { "Add note" }, th.dark))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.notes.note.update(cx, |input, cx| {
                                    input.set_value(note.clone());
                                    input.focus(window);
                                    cx.notify();
                                });
                                app.notes.confirm_delete = None;
                                app.notes.editing = Some(key.clone());
                                cx.notify();
                            })),
                    )
                    .child(
                        icon_button(("notes-del", n), Icon::Delete, false, None, th)
                            .tooltip(tip(
                                if is_bookmark {
                                    "Delete bookmark"
                                } else {
                                    "Delete saved passage"
                                },
                                th.dark,
                            ))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.request_delete_note_entry(
                                    del_key_row.0.clone(),
                                    del_key_row.1.clone(),
                                    cx,
                                );
                            })),
                    )
                }),
        )
        .when(noted && !editing, |d| {
            d.child(
                div()
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .bg(with_alpha(th.mauve, 0.10))
                    .text_size(th.sz(13.0))
                    .text_color(th.text)
                    .child(item.note.clone()),
            )
        })
        .when(confirming, |d| {
            let prompt = if is_bookmark {
                "This bookmark has a private note attached. You can clear only the note, or delete the bookmark and its note."
            } else if noted {
                "Delete saved passage? The attached note will be deleted too."
            } else {
                "Delete saved passage?"
            };
            d.child(
                div()
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(with_alpha(th.red, if th.dark { 0.12 } else { 0.08 }))
                    .border_1()
                    .border_color(with_alpha(th.red, if th.dark { 0.30 } else { 0.24 }))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(th.sz(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.text)
                            .child(prompt),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                button(
                                    ("notes-del-keep", n),
                                    "Cancel",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.notes.confirm_delete = None;
                                    cx.notify();
                                })),
                            )
                            .when(is_bookmark && noted, |row| {
                                row.child(
                                    button(
                                        ("notes-del-clear-note", n),
                                        "Clear note only",
                                        None,
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.clear_note_entry_note(
                                            clear_key.0.clone(),
                                            clear_key.1.clone(),
                                            cx,
                                        );
                                    })),
                                )
                            })
                            .child(
                                button(
                                    ("notes-del-confirm", n),
                                    if is_bookmark {
                                        "Delete bookmark"
                                    } else {
                                        "Delete passage"
                                    },
                                    Some(Icon::Delete),
                                    ButtonVariant::Danger,
                                    false,
                                    th,
                                )
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.confirm_delete_note_entry(
                                        confirm_key.0.clone(),
                                        confirm_key.1.clone(),
                                        is_bookmark,
                                        cx,
                                    );
                                })),
                            ),
                    ),
            )
        })
        .when(editing, |d| {
            d.child(text_input(&app.notes.note, th, window, cx)).child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        button(
                            "notes-edit-delete",
                            if is_bookmark {
                                "Delete bookmark"
                            } else {
                                "Delete passage"
                            },
                            Some(Icon::Delete),
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.request_delete_note_entry(
                                del_key_edit.0.clone(),
                                del_key_edit.1.clone(),
                                cx,
                            );
                        })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                button(
                                    "notes-cancel",
                                    "Cancel",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.notes.editing = None;
                                    cx.notify();
                                })),
                            )
                            .child(
                                button(
                                    "notes-save",
                                    "Save note",
                                    Some(Icon::Confirm),
                                    ButtonVariant::Primary,
                                    false,
                                    th,
                                )
                                .on_click(cx.listener(|app, _, _, cx| app.save_entry_note(cx))),
                            ),
                    ),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, excerpt: &str, note: &str, updated_at: u64) -> SavedItem {
        SavedItem {
            id: id.into(),
            chapter: 0,
            start: 0,
            end: 0,
            chapter_label: "Chapter 1".into(),
            excerpt: excerpt.into(),
            note: note.into(),
            created: 0,
            updated_at,
        }
    }

    fn ids(text: &str, noted_only: bool) -> Vec<(String, Vec<String>)> {
        let passages = HashMap::from([
            (
                "a".to_owned(),
                vec![item("a1", "說話", "", 1), item("a2", "天气", "Weather", 5)],
            ),
            ("b".to_owned(), vec![item("b1", "江湖", "the scene", 9)]),
            // Not in the Library, or in another language.
            ("gone".to_owned(), vec![item("x", "江湖", "x", 20)]),
        ]);
        let bookmarks = HashMap::from([(
            "a".to_owned(),
            vec![item("m1", "", "", 30), item("m2", "", "come back", 3)],
        )]);
        collect(
            [("a", "红楼梦"), ("b", "Wuxia")].into_iter(),
            &passages,
            &bookmarks,
            |_, i| i.chapter_label.clone(),
            &Query::new(text, true),
            noted_only,
        )
        .into_iter()
        .map(|(b, _, e)| (b, e.into_iter().map(|e| e.item.id).collect()))
        .collect()
    }

    fn list(rows: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        rows.iter()
            .map(|(b, e)| ((*b).to_owned(), e.iter().map(|s| (*s).to_owned()).collect()))
            .collect()
    }

    #[test]
    fn lists_newest_first_and_searches_everything() {
        assert_eq!(
            ids("", false),
            list(&[("b", &["b1"]), ("a", &["a2", "m2", "a1"])])
        );
        assert_eq!(ids("", true), list(&[("b", &["b1"]), ("a", &["a2", "m2"])]));
        assert_eq!(ids("WEATHER", false), list(&[("a", &["a2"])]));
        assert_eq!(ids("说话", false), list(&[("a", &["a1"])]));
        assert_eq!(ids("紅樓", false), list(&[("a", &["a2", "m2", "a1"])]));
        assert!(ids("nothing", false).is_empty());
    }
}
