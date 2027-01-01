//! "Replace file…": another file for a book, compared with the old one first.

use super::*;
use crate::replace::{Kept, Moved, compare};
use hanstat::android_lan_core::tombstones::LocalSyncTombstones;
use hanstat::extract::InputOptions;
use hanstat_reading_core::epub::Epub;
use hanstat_reading_core::realign::{Found, OTHER_BOOK, Realign};
use std::path::PathBuf;

/// The open dialog.
pub struct ReplaceFile {
    old: String,
    pub title: String,
    path: PathBuf,
    pub name: String,
    /// The book is marked as read and its words count as known.
    pub has_words: bool,
    /// Take the known words from the new file.
    pub update_words: bool,
    /// Nothing while the files are compared.
    pub found: Option<Result<Compared, String>>,
}

pub struct Compared {
    new: String,
    /// Nothing when the old file can't be read any more.
    text: Option<Arc<Realign>>,
    pub format: (String, String),
    /// Only when they differ.
    pub lang: Option<(Lang, Lang)>,
    /// The chapter, and how its text was found. Without: the place is that of
    /// the new file's own book, which was read later.
    pub place: Option<(String, Option<Found>)>,
    /// Notes and bookmarks whose text was found, and all of them.
    pub notes: (usize, usize),
    /// The title of the new file's own book in the Library.
    pub in_library: Option<String>,
}

impl Compared {
    pub fn shared(&self) -> Option<f32> {
        self.text.as_ref().map(|t| t.shared)
    }
    pub fn chapters(&self) -> Option<(usize, usize)> {
        self.text.as_ref().map(|t| t.chapters())
    }
    pub fn other_book(&self) -> bool {
        self.shared().is_some_and(|s| s < OTHER_BOOK)
    }
}

/// A new file that takes the place of book `old`.
pub(super) struct Replacing {
    pub old: String,
    pub text: Option<Arc<Realign>>,
    /// Where the new file's own book was left, before it was opened now.
    pub was_at: Option<rs::LeftAt>,
}

fn format_of(path: &std::path::Path) -> String {
    let ext = path.extension().and_then(|e| e.to_str());
    ext.unwrap_or("?").to_uppercase()
}

fn chapter_name(book: &Epub, spine: u32) -> String {
    let own = book.toc.iter().rev().find(|t| t.spine <= spine as usize);
    let own = own.map(|t| t.label.trim()).filter(|l| !l.is_empty());
    own.map_or_else(|| format!("Chapter {}", spine + 1), str::to_owned)
}

fn compare_with(
    old: &str,
    had: (PathBuf, InputOptions),
    path: &std::path::Path,
    titles: &std::collections::HashMap<String, String>,
) -> Result<Compared, String> {
    let new = hanstat::history::file_id(path).map_err(|e| format!("Can’t read the file: {e}"))?;
    if new == old {
        return Err("This is already the book’s file.".into());
    }
    if hanstat::comics::is_comic_epub(path) {
        return Err("This EPUB is a comic, not a book of text.".into());
    }
    let open = |p: &std::path::Path, o: InputOptions| Epub::open(p, o.encoding, o.language);
    // The encoding was that of the old file.
    let input = InputOptions {
        language: had.1.language,
        ..Default::default()
    };
    let book = open(path, input)?;
    let before = open(&had.0, had.1).ok();
    let text = before.as_ref().map(|b| Realign::of(b, &book));
    let there = rs::left_at(&new);
    let place = rs::left_at(old).map(|p| {
        let moved = Moved::of(text.as_ref()).place(p);
        if let Some(there) = there.filter(|t| {
            let at = |p: rs::LeftAt| (p.spine, p.offset, p.source);
            at(*t) != at(moved) && at(moved.or_later(*t)) == at(*t)
        }) {
            let last = book.spine.len().saturating_sub(1) as u32;
            return (chapter_name(&book, there.spine.min(last)), None);
        }
        let (now, how) = match &text {
            Some(t) => {
                let m = match p.source {
                    Some(source) => t.place(p.spine, source),
                    None => t.counted_place(p.spine, p.offset),
                };
                (m.spine, m.found)
            }
            None => (p.spine, Found::Rough),
        };
        let last = book.spine.len().saturating_sub(1) as u32;
        (chapter_name(&book, now.min(last)), Some(how))
    });
    let items = hanstat::android_lan_core::saved::load_book(old);
    let found = text.as_ref().map_or(0, |t| {
        let all = items.iter();
        let all = all.map(|i| (i.spine, i.start, i.end, i.passage.as_deref()));
        t.passages(all).iter().filter(|m| m.found).count()
    });
    let lang = before.map(|b| (b.lang, book.lang));
    Ok(Compared {
        in_library: titles.get(&new).cloned(),
        new,
        text: text.map(Arc::new),
        format: (format_of(&had.0), format_of(path)),
        lang: lang.filter(|(a, b)| a != b),
        place,
        notes: (found, items.len()),
    })
}

impl YeduApp {
    /// The Library's file of a book, and how it is read.
    pub(super) fn file_of(&self, id: &str) -> Option<(PathBuf, InputOptions)> {
        let entry = self.store.history.find(id)?;
        let own = hanstat::books::dir_in(&hanstat::history::History::path());
        let path = hanstat::books::stored(&own, id).unwrap_or_else(|| entry.path.clone());
        let input = self.store.settings.inputs_for(&path, Some(id));
        Some((path, input))
    }

    pub fn pick_replacement(&mut self, id: &str, cx: &mut Context<Self>) {
        self.home_cover_menu = None;
        self.book_more_open = false;
        cx.notify();
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new().set_title("Choose the new file");
            let dialog = dialog.add_filter("Books (EPUB, TXT)", &["epub", "txt"]);
            if let Some(file) = dialog.pick_file().await {
                let path = file.path().to_owned();
                let _ = this.update(cx, |app, cx| app.start_replacement(&id, path, cx));
            }
        })
        .detach();
    }

    /// Compare the file at `path` with that of book `old`, and show what
    /// replacing it would do.
    pub(super) fn start_replacement(&mut self, old: &str, path: PathBuf, cx: &mut Context<Self>) {
        let (Some(had), Some(entry)) = (self.file_of(old), self.store.history.find(old)) else {
            self.push_toast("Wait until the book is analysed", cx);
            return;
        };
        let mark = self.store.known.read_book(old);
        let name = path.file_name().unwrap_or_default();
        self.replace_file = Some(ReplaceFile {
            old: old.to_owned(),
            title: entry.title.clone(),
            name: name.to_string_lossy().into_owned(),
            path: path.clone(),
            has_words: mark.is_some_and(|m| !m.no_words),
            update_words: false,
            found: None,
        });
        self.push_modal(ActiveModal::ReplaceFile);
        // The place as it is on the screen now.
        self.save_reading_position();
        cx.notify();
        let books = self.store.books.iter();
        let titles = books.map(|b| (b.id.clone(), b.title.clone())).collect();
        let id = old.to_owned();
        cx.spawn(async move |this, cx| {
            let (old, file) = (id.clone(), path.clone());
            let compared = cx.background_executor();
            let compared = compared.spawn(async move { compare_with(&old, had, &file, &titles) });
            let compared = compared.await;
            let _ = this.update(cx, |app, cx| {
                let open = app.replace_file.as_mut();
                if let Some(r) = open.filter(|r| r.old == id && r.path == path) {
                    r.found = Some(compared);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// "Replace" in the dialog. The old book stays as it is until the new file
    /// is copied and analysed.
    pub fn confirm_replacement(&mut self, cx: &mut Context<Self>) {
        let ready = |r: &mut ReplaceFile| matches!(r.found, Some(Ok(_)));
        let Some(r) = self.replace_file.take_if(ready) else {
            return;
        };
        let Some(Ok(found)) = r.found else {
            return;
        };
        self.close_active_modal(None, cx);
        let (old, new) = (r.old, found.new);
        // Read in the language chosen for the book, already for this analysis.
        let chosen = self.store.settings.book_inputs.get(&old).copied();
        if let Some(chosen) = chosen {
            let input = InputOptions {
                language: chosen.language,
                ..Default::default()
            };
            let settings = &mut self.store.settings;
            if !settings.book_inputs.contains_key(&new) {
                settings.set_inputs_for(&new, input);
                let _ = settings.save();
            }
        }
        let was_at = rs::left_at(&new);
        let mut settings = self.store.settings.clone();
        if let Some(chosen) = settings.book_segmenters.get(&old).cloned() {
            let segmenters = &mut settings.book_segmenters;
            segmenters.entry(new.clone()).or_insert(chosen);
        }
        let known = self.store.known.clone();
        let segmenter = self.default_segmenter;
        let title = r.title;
        self.push_toast(format!("Replacing the file of “{title}”…"), cx);
        cx.spawn(async move |this, cx| {
            let path = r.path;
            let done = cx.background_executor().spawn(async move {
                let (full, entry) =
                    analyze_book_full(None, &path, None, segmenter, &settings, &known)?;
                let own = hanstat::books::is_own_in(&hanstat::models::app_dir(), &full.path);
                if full.id != new || !own {
                    return Err("The new file changed or could not be copied".to_owned());
                }
                let cover = crate::store::load_cover_from_disk(&full.id);
                Ok((entry, cover))
            });
            let done = done.await;
            let _ = this.update(cx, |app, cx| {
                let (entry, cover) = match done {
                    Ok(done) => done,
                    Err(e) => {
                        app.push_toast(format!("{e}. “{title}” is as it was."), cx);
                        return;
                    }
                };
                let new = entry.id.clone();
                if app.store.history.find(&old).is_none() {
                    app.push_toast(format!("“{title}” is no longer in your Library"), cx);
                    return;
                }
                if let Err(e) = app.store.record_analysed(entry) {
                    app.push_toast(e, cx);
                    return;
                }
                let how = Replacing {
                    old,
                    text: found.text,
                    was_at,
                };
                app.replace_edition(how, &new, cx);
                if let Some(cover) = cover {
                    app.store.covers.insert(new.clone(), cover);
                }
                app.store.rebuild_books_from_history();
                if r.update_words {
                    app.read_words_again(&new, cx);
                }
                app.auto_detect_library_series(Some(&new), cx);
                app.trigger_library_recompute(cx);
                app.push_toast(format!("Replaced the file of “{title}”"), cx);
            });
        })
        .detach();
    }

    /// The words a read book taught, from its present file. Its dates stay.
    fn read_words_again(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(mark) = self.store.known.read_book(id).cloned() else {
            return;
        };
        let history = hanstat::history::History::path();
        let copy = hanstat::profile::read_copy_path_in(&history, id);
        let _ = std::fs::remove_file(copy);
        self.store.known.unset_read(id);
        let (percent, least) = (mark.percent, mark.min_count);
        let dates = (mark.started, mark.finished.unwrap_or_default());
        let ids = [id.to_owned()];
        let fold = self.fold_trad_simp;
        let saved = (self.store).save_read_marks(&ids, Some(dates), percent, least, fold);
        let now = self.store.known.read.iter_mut().find(|b| b.id == id);
        match (saved, now) {
            (Ok(()), Some(now)) => {
                now.finished = mark.finished;
                now.read = now.read.max(mark.read + 1);
                let _ = self.store.known.save();
            }
            (saved, _) => {
                self.store.known.set_read(mark);
                let _ = self.store.known.save();
                if let Err(e) = saved {
                    self.push_toast(e, cx)
                }
            }
        }
        self.known_rev = self.known_rev.wrapping_add(1);
    }

    /// Everything of book `how.old` goes to `new`, which is in the Library, and
    /// the old file is deleted.
    pub(super) fn replace_edition(&mut self, how: Replacing, new: &str, cx: &mut Context<Self>) {
        let old = how.old.as_str();
        let moved = Moved::of(how.text.as_deref());
        if self.store.open_book.as_ref().is_some_and(|b| b.id == old) {
            self.stop_reading_aloud();
            self.flush_reading_session();
        }
        let mut place = rs::left_at(old).map(|p| moved.place(p));
        if let (Some(p), Some(there)) = (place, how.was_at) {
            place = Some(p.or_later(there))
        }
        self.move_book(old, new, moved);
        if let Some(place) = place {
            self.put_place(new, place)
        }
        // With the title of the new file.
        self.store.rebuild_books_from_history();
        self.reopen(old, new, cx);
    }

    fn put_place(&mut self, new: &str, mut place: rs::LeftAt) {
        if let Some(book) = self.store.open_book.as_mut().filter(|b| b.id == new) {
            let last = book.chapters.len().saturating_sub(1) as u32;
            if place.spine > last {
                (place.spine, place.offset, place.source) = (last, 0, None);
            }
            // Chapters without text may be left out of the list.
            let mut at = book.chapters.iter();
            let at = at.position(|c| c.spine_idx as u32 >= place.spine);
            book.current_chapter = at.unwrap_or(last as usize);
            let ch = book.chapters.get(book.current_chapter);
            book.pending_place = place.source.or_else(|| {
                let ch = ch.filter(|ch| ch.loaded)?;
                Some(ch.source_for_counted(place.offset))
            });
        }
        rs::set_left_at_progress(
            new,
            place.spine as usize,
            place.offset as usize,
            place.source,
            place.progress,
        );
        let _ = rs::save();
    }

    fn stop_reading_aloud(&mut self) {
        self.tts.stop();
        self.tts.clear_error();
        self.reader_tts_playing = false;
    }

    /// [`Kept::move_book`], and what is on the screen follows.
    pub(super) fn move_book(&mut self, old: &str, new: &str, moved: Moved<'_>) {
        let cover = self.store.covers.contains_key(new);
        if cover {
            self.store.covers.remove(old);
        }
        let backup = self.reader_global_backup.as_mut();
        Kept {
            store: &mut self.store,
            prefs: &mut self.reader_prefs,
            behind_preset: backup.map(|b| &mut b.prefs),
            presets: &mut self.reader_presets,
            plan: &mut self.plan_settings,
        }
        .move_book(old, new, moved);
        self.lt_rekey(old, new);
        self.bookmarks = crate::reader_state::BookmarksStore::load();
        self.script_saved = crate::script_view::SavedState::load();
        self.known_rev = self.known_rev.wrapping_add(1);
        if self.lib_selected_ids.remove(old) {
            self.lib_selected_ids.insert(new.to_owned());
        }
        self.sync_conflicts.retain(|c| c.book_id != old);
        crate::sync_backend::update_left_places(|places| {
            places.remove(old);
        });
        self.left_places.retain(|l| l.book_id != old);
        if self.full_analysis.as_ref().is_some_and(|a| a.id == old) {
            self.full_analysis = None;
        }
    }

    /// The old text of a replaced book is still shown. Open the new one there.
    fn reopen(&mut self, old: &str, new: &str, cx: &mut Context<Self>) {
        if self.store.open_book.as_ref().is_none_or(|b| b.id != old) {
            return;
        }
        self.store.open_book = None;
        match self.route {
            Route::Reader => self.open_book_in_reader(new, cx),
            Route::Book => self.open_book_in_analysis(new, cx),
            _ => {}
        }
    }

    /// Books that got another file on another device. Theirs is moved here once
    /// the new file is in the Library. Until then the old one can be read.
    pub(super) fn follow_replacements(&mut self, cx: &mut Context<Self>) {
        if self.following_replacements {
            return;
        }
        let reading = match (self.route, &self.store.open_book) {
            (Route::Reader, Some(b)) => b.id.as_str(),
            _ => "",
        };
        let marks = LocalSyncTombstones::load();
        let pair = |(old, new): (&str, &str)| {
            let files = (self.file_of(old)?, self.file_of(new)?);
            let ready = old != reading && files.1.0.is_file();
            ready.then(|| (old.to_owned(), new.to_owned(), files))
        };
        let pairs: Vec<_> = marks.replaced_books().filter_map(pair).collect();
        if pairs.is_empty() {
            return;
        }
        self.following_replacements = true;
        cx.spawn(async move |this, cx| {
            for (old, new, (had, has)) in pairs {
                let text = cx
                    .background_executor()
                    .spawn(async move { compare((&had.0, had.1), (&has.0, has.1)).ok() });
                let text = text.await;
                let _ = this.update(cx, |app, cx| {
                    let here = |id| app.store.history.find(id).is_some();
                    if here(&old) && here(&new) {
                        app.move_book(&old, &new, Moved::of(text.as_ref()));
                        app.reopen(&old, &new, cx)
                    }
                });
            }
            let _ = this.update(cx, |app, cx| {
                app.following_replacements = false;
                app.store.rebuild_books_from_history();
                app.trigger_library_recompute(cx);
            });
        })
        .detach();
    }
}
