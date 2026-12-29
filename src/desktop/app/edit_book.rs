//! "Edit book": cover, title, author, series and volume of a book
//! (docs/book-covers-plan.md). The book file is never changed.

use super::*;
use crate::cover_panel::{Choice, CoverPanel, Given, Of};
use hanstat::covers::CoverMark;
use hanstat::settings::{BookAuthor, BookSeriesOverride};

/// Longest title and author, in characters.
const LONGEST: usize = 250;

pub struct BookEdit {
    pub id: String,
    pub lang: Lang,
    pub title: Entity<TextInput>,
    pub author: Entity<TextInput>,
    pub series: Entity<TextInput>,
    pub volume: Entity<TextInput>,
    title_before: String,
    author_before: String,
    /// What the file says, where that is known.
    pub file_title: String,
    pub file_author: Option<String>,
    /// The user typed the series; else it follows the title.
    pub series_by_hand: bool,
    series_changed: bool,
    pub cover: Entity<CoverPanel>,
    pub error: Option<String>,
}

/// What is told about a book, for Save and for its Undo.
#[derive(Clone, Default)]
struct BookChange {
    id: String,
    title: Option<String>,
    author: Option<String>,
    series: Option<BookSeriesOverride>,
}

#[derive(Clone)]
pub struct EditUndo(Undo);

#[derive(Clone)]
enum Undo {
    Book(BookChange, Option<CoverMark>),
    Comic(Box<hanstat::comics::Comic>, Option<CoverMark>),
}

impl EditUndo {
    /// `cover` is the mark a changed cover had before.
    pub fn comic(before: hanstat::comics::Comic, cover_changed: bool) -> Self {
        let cover = cover_changed.then(|| before.cover.clone().unwrap_or_default());
        Self(Undo::Comic(Box::new(before), cover))
    }
}

pub fn tenths(volume: u32) -> String {
    match volume % 10 {
        0 => (volume / 10).to_string(),
        part => format!("{}.{part}", volume / 10),
    }
}

/// Fields that open a dialog's name suggestions.
#[derive(Clone, Copy, PartialEq)]
pub enum NameField {
    Author,
    Series,
}

impl YeduApp {
    /// The series the Library shows for a book of this title.
    fn series_by_title(&self, id: &str, title: &str) -> Option<(String, String)> {
        let books = self.store.books.iter();
        let books = books.map(|b| (b.id.as_str(), if b.id == id { title } else { &b.title }));
        crate::views::library::series_from_title(id, books)
    }

    /// The series the Library shows for a book, with its volume.
    pub fn series_line(&self, id: &str) -> Option<String> {
        type Told = (u64, String, Option<(String, String)>);
        thread_local!(static TOLD: std::cell::RefCell<Option<Told>> = const { std::cell::RefCell::new(None) });
        let (name, volume) = match self.store.settings.book_series.get(id) {
            Some(own) => {
                let name = own.series.clone().filter(|s| !s.trim().is_empty())?;
                let volume = own.series_index_tenths.filter(|t| *t > 0);
                (name, volume.map(tenths).unwrap_or_default())
            }
            // Pages ask on every frame; titles rarely change.
            None => TOLD.with_borrow_mut(|told| {
                let rev = self.store.books_rev;
                if !matches!(told, Some((r, of, _)) if *r == rev && of == id) {
                    let book = self.store.books.iter().find(|b| b.id == id);
                    let found = book.and_then(|b| self.series_by_title(id, &b.title));
                    *told = Some((rev, id.to_owned(), found));
                }
                told.as_ref().and_then(|(_, _, found)| found.clone())
            })?,
        };
        Some(match volume.is_empty() {
            true => name,
            false => format!("{name} · #{volume}"),
        })
    }

    pub fn edit_book(&mut self, id: &str, given: Option<Given>, cx: &mut Context<Self>) {
        self.home_cover_menu = None;
        self.book_more_open = false;
        let Some(book) = self.store.books.iter().find(|b| b.id == id).cloned() else {
            self.push_toast("Wait until the book is analysed", cx);
            return;
        };
        let app = cx.weak_entity();
        let field = |hint: &'static str, value: &str, series: bool, cx: &mut Context<Self>| {
            let (typed, saved, pasted) = (app.clone(), app.clone(), app.clone());
            let value = value.to_owned();
            cx.new(|cx| {
                let mut field = TextInput::new(hint, None, cx)
                    .on_submit(move |_, _, cx| {
                        let app = saved.clone();
                        // The field is still in use until this returns.
                        cx.defer(move |cx| {
                            let _ = app.update(cx, |app, cx| app.save_book_edit(cx));
                        });
                    })
                    .on_change(move |_, _, cx| {
                        let _ = typed.update(cx, |app, cx| {
                            if let Some(e) = app.book_edit.as_mut() {
                                e.error = None;
                                if series {
                                    (e.series_by_hand, e.series_changed) = (true, true);
                                }
                            }
                            cx.notify();
                        });
                    })
                    .on_paste(move |item, _, cx| {
                        let given = Given::copied(item);
                        given.is_some_and(|given| {
                            let taken = pasted.update(cx, |app, cx| app.give_cover(given, cx));
                            taken.unwrap_or(false)
                        })
                    });
                field.set_value(value);
                field
            })
        };
        let set = self.store.settings.book_series.get(id);
        let set = set.filter(|s| s.updated_at > 0).cloned();
        let by_hand = set.is_some();
        let (series, volume) = match set {
            Some(s) => {
                let name = s.series.filter(|s| !s.trim().is_empty());
                let volume = s.series_index_tenths.filter(|&t| t > 0).unwrap_or(10);
                name.map(|n| (n, tenths(volume)))
            }
            None => self.series_by_title(id, &book.title),
        }
        .unwrap_or_default();
        let file = hanstat::books::dir_in(&hanstat::history::History::path());
        let file = hanstat::books::stored(&file, id).unwrap_or_else(|| book.path.clone());
        let read = book.marked_read || book.is_completed();
        let of = Of::Book {
            id: id.to_owned(),
            file,
            reached: (!read).then(|| rs::left_at(id).map_or(0, |p| p.spine)),
        };
        let mark = hanstat::covers::store().mark(id).filter(|m| m.at > 0);
        let title = field("Title", &book.title, false, cx);
        let cover = cx.new(|cx| CoverPanel::new(of, mark, cx));
        cx.observe(&cover, |_, _, cx| cx.notify()).detach();
        cx.observe(&title, |app, title, cx| app.title_typed(&title, cx))
            .detach();
        if let Some(given) = given {
            cover.update(cx, |c, cx| c.take(given, cx));
        }
        let file_title = match self.store.is_renamed(id) {
            true => self.store.file_title(id).unwrap_or_default().to_owned(),
            false => book.title.clone(),
        };
        self.let_go_of_covers(cx);
        self.book_edit = Some(BookEdit {
            id: id.to_owned(),
            lang: book.lang,
            title,
            author: field("Author", &book.author, false, cx),
            series: field("Series", &series, true, cx),
            volume: field("1", &volume, true, cx),
            title_before: book.title.clone(),
            author_before: book.author.clone(),
            file_title,
            file_author: self.store.file_authors.get(id).cloned(),
            series_by_hand: by_hand,
            series_changed: false,
            cover,
            error: None,
        });
        self.push_modal(ActiveModal::EditBook);
        cx.notify();
    }

    /// A series from the title follows it while it is typed.
    fn title_typed(&mut self, title: &Entity<TextInput>, cx: &mut Context<Self>) {
        let Some(e) = self.book_edit.as_ref() else {
            return;
        };
        if e.series_by_hand || e.title != *title {
            return;
        }
        let typed = title.read(cx).value.trim().to_owned();
        let (name, number) = self.series_by_title(&e.id, &typed).unwrap_or_default();
        for (field, value) in [(&e.series, name), (&e.volume, number)] {
            if field.read(cx).value != value {
                field.update(cx, |f, _| f.set_value(value));
            }
        }
        cx.notify();
    }

    pub fn use_file_title(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = &self.book_edit {
            let theirs = e.file_title.clone();
            e.title.update(cx, |t, cx| {
                t.set_value(theirs);
                cx.notify();
            });
        }
    }

    pub fn use_file_author(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = &self.book_edit {
            let theirs = e.file_author.clone().unwrap_or_default();
            e.author.update(cx, |t, cx| {
                t.set_value(theirs);
                cx.notify();
            });
        }
    }

    /// Empties the series, or takes it from the title.
    pub fn set_book_series(&mut self, detect: bool, cx: &mut Context<Self>) {
        let Some(e) = self.book_edit.as_mut() else {
            return;
        };
        let title = e.title.read(cx).value.clone();
        let found = detect
            .then(|| hanstat_reading_core::series::detect_from_title(&title))
            .flatten();
        if detect && found.is_none() {
            e.error = Some("The title names no series.".into());
            cx.notify();
            return;
        }
        let (name, volume) = found.map_or_else(Default::default, |(n, v)| (n, tenths(v)));
        (e.series_by_hand, e.series_changed, e.error) = (true, true, None);
        e.series.update(cx, |t, _| t.set_value(name));
        e.volume.update(cx, |t, _| t.set_value(volume));
        cx.notify();
    }

    /// Names in the Library that go on with what is typed.
    pub fn known_names(&self, field: NameField, typed: &str, comics: bool) -> Vec<String> {
        let typed = typed.trim().to_lowercase();
        if typed.is_empty() {
            return Vec::new();
        }
        let mut names: Vec<String> = match (field, comics) {
            (NameField::Author, _) => {
                let books = self.store.books.iter().map(|b| b.author.clone());
                let comics = self.comics.comics.iter().map(|c| c.author.clone());
                books.chain(comics).collect()
            }
            (NameField::Series, true) => {
                let comics = self.comics.comics.iter();
                comics.map(|c| c.series.clone()).collect()
            }
            (NameField::Series, false) => {
                crate::views::library::series_names(&self.store.books, &self.store.settings)
            }
        };
        names.retain(|n| {
            let n = n.trim().to_lowercase();
            n != typed && n.contains(&typed)
        });
        names.sort_by_key(|n| (!n.to_lowercase().starts_with(&typed), n.clone()));
        names.dedup();
        names.truncate(5);
        names
    }

    /// The cover part of the open dialog.
    pub fn cover_panel(&self) -> Option<Entity<CoverPanel>> {
        match self.active_modal? {
            ActiveModal::EditBook => self.book_edit.as_ref().map(|e| e.cover.clone()),
            ActiveModal::ComicDetails => self.comics.details.as_ref().map(|d| d.cover.clone()),
            _ => None,
        }
    }

    /// Shows a picture that was pasted or dropped in the open dialog.
    pub fn give_cover(&mut self, given: Given, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.cover_panel() else {
            return false;
        };
        panel.update(cx, |p, cx| p.take(given, cx));
        if let Some(d) = self.comics.details.as_mut() {
            d.choosing = true;
        }
        cx.notify();
        true
    }

    /// Files dropped on the open dialog.
    pub fn drop_on_dialog(&mut self, files: &ExternalPaths, cx: &mut Context<Self>) {
        match crate::cover_panel::picture_in(files) {
            Some(file) => drop(self.give_cover(Given::File(file), cx)),
            None => self.push_toast("Drop a picture here", cx),
        }
    }

    /// A name was taken from the suggestions under a field.
    pub fn name_chosen(&mut self, field: NameField) {
        if let Some(e) = self.book_edit.as_mut() {
            e.error = None;
            if field == NameField::Series {
                (e.series_by_hand, e.series_changed) = (true, true);
            }
        }
    }

    /// Ctrl+V outside of a text field. `false` when it was not for a cover.
    pub fn paste_cover(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(panel) = self.cover_panel() {
            panel.update(cx, |p, cx| p.paste(cx));
            if let Some(d) = self.comics.details.as_mut() {
                d.choosing = true;
            }
            cx.notify();
            return true;
        }
        if self.active_modal.is_some() || self.route != Route::Book {
            return false;
        }
        let given = cx.read_from_clipboard().and_then(|i| Given::copied(&i));
        let (Some(given), Some(open)) = (given, &self.store.open_book) else {
            return false;
        };
        let id = open.id.clone();
        self.edit_book(&id, Some(given), cx);
        true
    }

    /// The pictures of a closing dialog may leave the graphics card.
    pub fn let_go_of_covers(&mut self, cx: &mut Context<Self>) {
        let book = self.book_edit.take().map(|e| e.cover);
        let comic = self.comics.details.take().map(|d| d.cover);
        for panel in book.into_iter().chain(comic) {
            let pictures = panel.update(cx, |p, _| p.let_go());
            self.comic_retired.extend(pictures);
        }
    }

    pub(super) fn drag_cover(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let width = crate::cover_panel::WIDE * self.theme().ui_scale;
        if let Some(panel) = self.cover_panel()
            && panel.read(cx).is_dragging()
        {
            panel.update(cx, |p, cx| match ev.pressed_button {
                Some(MouseButton::Left) => p.drag_to(ev.position, width, cx),
                _ => p.end_drag(cx),
            });
        }
    }

    pub(super) fn end_cover_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.cover_panel() {
            panel.update(cx, |p, cx| p.end_drag(cx));
        }
    }

    pub fn save_book_edit(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.book_edit.as_ref() else {
            return;
        };
        let read = |field: &Entity<TextInput>| field.read(cx).value.trim().to_owned();
        let (title, author) = (read(&e.title), read(&e.author));
        let (series, volume) = (read(&e.series), read(&e.volume));
        let long = |s: &str| s.chars().count() > LONGEST;
        let number = match volume.replace(',', ".").parse::<f64>() {
            Ok(v) if v > 0.0 && v <= 10_000.0 => Some(((v * 10.0).round() as u32).max(1)),
            _ if volume.is_empty() => Some(10),
            _ => None,
        };
        let error = if title.is_empty() {
            Some("Enter a title.".to_owned())
        } else if long(&title) || long(&author) || long(&series) {
            Some(format!("At most {LONGEST} characters."))
        } else if e.series_changed && !series.is_empty() && number.is_none() {
            Some("The volume is a number, such as 1 or 2.5.".to_owned())
        } else {
            None
        };
        if error.is_some() {
            if let Some(e) = self.book_edit.as_mut() {
                e.error = error;
            }
            cx.notify();
            return;
        }
        let (id, choice) = (e.id.clone(), e.cover.read(cx).choice());
        let mut change = BookChange {
            id: id.clone(),
            ..BookChange::default()
        };
        let mut before = change.clone();
        if title != e.title_before {
            before.title = Some(e.title_before.clone());
            change.title = Some(title);
        }
        if author != e.author_before {
            before.author = Some(e.author_before.clone());
            change.author = Some(author);
        }
        if e.series_changed {
            let name = Some(series).filter(|s| !s.is_empty());
            let now = BookSeriesOverride {
                series_index_tenths: name.is_some().then_some(number).flatten(),
                series: name,
                updated_at: 0,
            };
            let old = self.store.settings.book_series.get(&id).cloned();
            let old = old.filter(|s| s.updated_at > 0).unwrap_or_else(|| {
                // It came from the title. That can't be told to other devices,
                // which may know the new one by now.
                let auto = self.series_by_title(&id, &e.title_before);
                let volume = |v: &str| v.parse::<f64>().map_or(10, |v| (v * 10.0) as u32);
                BookSeriesOverride {
                    series_index_tenths: auto.as_ref().map(|(_, v)| volume(v)),
                    series: auto.map(|(n, _)| n),
                    updated_at: 0,
                }
            });
            if (&old.series, old.series_index_tenths) != (&now.series, now.series_index_tenths) {
                before.series = Some(old);
                change.series = Some(now);
            }
        }
        let cover = !choice.is_same();
        let names = change.title.is_some() || change.author.is_some() || change.series.is_some();
        self.close_active_modal(None, cx);
        if !names && !cover {
            return;
        }
        let said = match (&change, cover) {
            (_, true) if !names => "Cover changed",
            (
                BookChange {
                    title: Some(_),
                    author: None,
                    series: None,
                    ..
                },
                false,
            ) => "Book renamed",
            (
                BookChange {
                    title: None,
                    author: None,
                    ..
                },
                false,
            ) => "Series updated",
            _ => "Book updated",
        };
        let old_mark = cover.then(|| hanstat::covers::store().mark(&id).unwrap_or_default());
        self.change_book(change, choice, cx);
        self.say_edited(said, EditUndo(Undo::Book(before, old_mark)), cx);
    }

    pub fn say_edited(&mut self, said: &str, undo: EditUndo, cx: &mut Context<Self>) {
        self.push_toast_for(said, 8, None, cx);
        if let Some(toast) = self.toast.as_mut() {
            toast.edit = Some(undo);
        }
    }

    fn change_book(&mut self, change: BookChange, cover: Choice, cx: &mut Context<Self>) {
        let now = crate::sync_backend::now_unix_ms();
        let BookChange {
            id,
            title,
            author,
            series,
        } = change;
        let mut names = false;
        if let Some(title) = title {
            let before = self.store.settings.book_titles_updated.get(&id);
            let at = now.max(before.map_or(0, |b| b + 1));
            if let Err(e) = self.store.rename(&id, &title, at) {
                self.push_toast(e, cx);
            }
            let _ = self.store.known.save();
            let _ = rs::save();
            names = true;
        }
        if let Some(author) = author {
            let authors = &mut self.store.settings.book_authors;
            let updated_at = now.max(authors.get(&id).map_or(0, |b| b.updated_at + 1));
            authors.insert(id.clone(), BookAuthor { author, updated_at });
            names = true;
        }
        if let Some(mut series) = series {
            let all = &mut self.store.settings.book_series;
            series.updated_at = now.max(all.get(&id).map_or(0, |b| b.updated_at + 1));
            all.insert(id.clone(), series);
            names = true;
        }
        if names {
            if let Err(e) = self.store.settings.save() {
                self.push_toast(e.to_string(), cx);
            }
            self.store.rebuild_books_from_history();
            self.auto_refresh_done_key = None;
            self.trigger_library_recompute(cx);
        }
        if !cover.is_same() {
            self.change_book_cover(id, cover, cx);
        }
        cx.notify();
    }

    fn change_book_cover(&mut self, id: String, cover: Choice, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move {
                    if let Some(mark) = cover.settle()? {
                        hanstat::covers::store().choose(&id, mark)?;
                    }
                    Ok::<(), String>(())
                })
                .await;
            let _ = this.update(cx, |app, cx| match done {
                Ok(()) => app.make_due_covers(cx),
                Err(e) => app.push_toast(format!("The cover was not changed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn undo_edit(&mut self, undo: EditUndo, cx: &mut Context<Self>) {
        self.toast = None;
        match undo.0 {
            Undo::Book(before, mark) => {
                let cover = mark.map_or(Choice::Same, Choice::Mark);
                self.change_book(before, cover, cx);
            }
            Undo::Comic(before, mark) => {
                let cover = mark.map_or(Choice::Same, Choice::Mark);
                self.write_comic(*before, cover, cx);
            }
        }
        cx.notify();
    }
}
