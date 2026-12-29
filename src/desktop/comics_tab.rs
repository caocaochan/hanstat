//! The Comics tab: the list of the user's comics, their covers, and what can
//! be done with them (docs/comics-plan.md §4.2). Drawing is in
//! `views/comics.rs`; what the cards say is `hanstat_comics::cards`.

use crate::app::edit_book::EditUndo;
use crate::app::{ActiveModal, Route, YeduApp};
use crate::cover_panel::{Choice, CoverPanel, Given, Of};
use crate::text_input::TextInput;
use crate::web_tab::Section;
use gpui::{
    AppContext, Context, Entity, ListAlignment, ListOffset, ListState, Pixels, Point, RenderImage,
    px,
};
use hanstat::comics::{self, Comic, shelf};
use hanstat::covers::CoverMark;
use hanstat_comics::cards::{self, Card, Sort};
use hanstat_comics::home::{From, Going};
use hanstat_comics::picture;
use hanstat_reading_core::{lang::Lang, series};
use image::Frame;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Covers kept decoded; more than fit on a large screen with a row to spare.
const COVERS: usize = 120;

#[derive(Clone)]
struct Cover {
    /// `None` while it is read, or when there is none.
    image: Option<Arc<RenderImage>>,
    /// The choice it shows.
    mark: Option<CoverMark>,
    width: u32,
    used: u64,
}

/// The menu of a card, or of the comic to go on with.
pub struct CardMenu {
    /// Ids of the comics it is about.
    pub comics: Vec<String>,
    pub next: String,
    pub at: Point<Pixels>,
}

/// The dialog about one comic.
pub struct Details {
    pub comic: Comic,
    /// As it was, for Undo.
    before: Comic,
    /// Opened because the file is gone.
    pub missing: bool,
    /// What the file is and how large.
    pub about: String,
    pub title: Entity<TextInput>,
    pub series: Entity<TextInput>,
    pub volume: Entity<TextInput>,
    pub author: Entity<TextInput>,
    pub cover: Entity<CoverPanel>,
    /// The choices for the cover are open.
    pub choosing: bool,
    pub busy: Option<&'static str>,
    pub error: Option<String>,
    /// A picked file that is another comic.
    pub other: Option<PathBuf>,
}

/// Comics about to be taken off the list.
pub struct Removing {
    pub comics: Vec<Comic>,
}

pub struct ComicsTab {
    pub comics: Vec<Comic>,
    /// Only on other devices: their file was not added here.
    pub elsewhere: Vec<Comic>,
    pub elsewhere_open: bool,
    /// What Home offers to go on with, and whether that is to be read again.
    pub home: Vec<Going>,
    pub home_is_old: bool,
    pub loaded: bool,
    pub cards: Vec<Card>,
    /// What to go on reading, indexes into `comics`.
    pub going: Vec<usize>,
    pub languages: Vec<Lang>,
    pub lang: Option<Lang>,
    pub sort: Sort,
    pub search: Entity<TextInput>,
    /// The series that is open, by its key.
    pub series: Option<String>,
    pub scroll: ListState,
    /// Where the shelf was when a series was opened.
    shelf_at: ListOffset,
    /// Where to scroll once the rows are counted.
    scroll_to: Option<ListOffset>,
    /// The width the rows were laid out for.
    laid_out: f32,
    pub menu: Option<CardMenu>,
    /// How many of how many comics are added.
    pub adding: Option<(usize, usize)>,
    pub details: Option<Details>,
    pub removing: Option<Removing>,
    /// The comic that was left by going to another tab.
    left: Option<String>,
    /// A comic is being read from the disk.
    pub opening: bool,
    /// It is being opened again.
    pub returning: bool,
    covers: HashMap<String, Cover>,
    frame: u64,
    making_covers: bool,
}

impl ComicsTab {
    pub fn new(sort: &str, cx: &mut Context<YeduApp>) -> Self {
        let app = cx.entity().downgrade();
        let search = cx.new(|cx| {
            TextInput::new("Search comics", Some(crate::icons::Icon::Find), cx).on_change(
                move |_, _, cx| {
                    // Later: the shelf reads this field, which is in use here.
                    let app = app.clone();
                    cx.defer(move |cx| {
                        let _ = app.update(cx, |app, cx| app.refresh_comic_cards(true, cx));
                    });
                },
            )
        });
        Self {
            comics: Vec::new(),
            elsewhere: Vec::new(),
            elsewhere_open: false,
            home: Vec::new(),
            home_is_old: true,
            loaded: false,
            cards: Vec::new(),
            going: Vec::new(),
            languages: Vec::new(),
            lang: None,
            sort: Sort::from_tag(sort),
            search,
            series: None,
            scroll: ListState::new(0, ListAlignment::Top, px(300.0)),
            shelf_at: ListOffset::default(),
            scroll_to: None,
            laid_out: 0.0,
            opening: false,
            menu: None,
            adding: None,
            details: None,
            removing: None,
            left: None,
            returning: false,
            covers: HashMap::new(),
            frame: 0,
            making_covers: false,
        }
    }

    /// The open series' card.
    pub fn open_series(&self) -> Option<&Card> {
        let key = self.series.as_ref()?;
        self.cards.iter().find(|c| c.key == *key && c.is_series())
    }

    pub fn get(&self, id: &str) -> Option<&Comic> {
        self.comics.iter().find(|c| c.id == id)
    }

    pub fn next_frame(&mut self) {
        self.frame += 1;
    }

    /// Tells the list how many rows there are; it stays where it was.
    pub fn lay_out(&mut self, rows: usize, width: f32) {
        if self.scroll.item_count() != rows || self.laid_out != width {
            let at = self.scroll.logical_scroll_top();
            self.scroll.reset(rows);
            self.scroll.scroll_to(at);
            self.laid_out = width;
        }
        if let Some(at) = self.scroll_to.take() {
            self.scroll.scroll_to(at);
        }
    }
}

fn read_cover(comic: &Comic, width: u32) -> Option<Arc<RenderImage>> {
    let bytes = std::fs::read(shelf().cover(comic)).ok()?;
    let image = picture::decode(&bytes).ok()?;
    // As wide as the card, or wider when the page is not as tall: it is cut.
    let shape = image.width() as f32 / image.height().max(1) as f32;
    let width = (width as f32 * (shape * 1.5).max(1.0)).ceil() as u32;
    let (_, mut tiles) = picture::bgra_tiles(&image, width, u32::MAX >> 8, true);
    let image = tiles.pop().filter(|_| tiles.is_empty())?;
    // Cut to the card, two by three: what sticks out would be drawn.
    let (w, h) = image.dimensions();
    let (cut_w, cut_h) = (w.min((h * 2).div_ceil(3)), h.min((w * 3).div_ceil(2)));
    let image = match (w - cut_w, h - cut_h) {
        (0, 0) => image,
        (x, y) => image::imageops::crop_imm(&image, x / 2, y / 2, cut_w, cut_h).to_image(),
    };
    Some(Arc::new(RenderImage::new(vec![Frame::new(image)])))
}

impl YeduApp {
    /// Words on the screen can be looked up.
    pub fn is_reading(&self) -> bool {
        self.route == Route::Reader || self.no_book_shown()
    }

    /// Whether pages fill the window, without the app's own bars.
    pub fn fills_window(&self) -> bool {
        if self.route == Route::Review {
            return self.studying();
        }
        match self.web_shown() {
            Some(page) => self.web.full || page.chapter().is_some(),
            None => self.is_reading() && !self.bili_text_shown(),
        }
    }

    /// Settings > Comics.
    pub fn switch_comics(&mut self, cx: &mut Context<Self>) {
        let on = !self.store.settings.comics;
        if !on && self.route == Route::Comics {
            self.navigate(Route::Home, cx);
        }
        self.store.settings.comics = on;
        self.comics.home_is_old = true;
        let _ = self.store.settings.save();
        cx.notify();
    }

    /// Going to Comics: back to the comic that was open, else to the shelf.
    pub fn enter_comics(&mut self, cx: &mut Context<Self>) {
        self.reload_comics(None, cx);
        self.enter_web(cx);
        if let Some(id) = self.comics.left.clone() {
            self.comics.returning = true;
            self.open_comic(&id, cx);
        }
    }

    /// A sync brought something.
    pub fn comics_synced(&mut self, cx: &mut Context<Self>) {
        self.comics.home_is_old = true;
        if self.route == Route::Comics {
            self.reload_comics(None, cx);
            self.reload_web_places(cx);
            self.reload_bili_history(cx);
        }
        cx.notify();
    }

    /// Reads what Home offers to go on with, if that may have changed.
    pub fn refresh_home_comics(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.comics.home_is_old) {
            return;
        }
        if !self.store.settings.comics {
            self.comics.home.clear();
            return;
        }
        cx.spawn(async move |this, cx| {
            let task = cx.background_executor().spawn(async { comics::going(8) });
            // The Comics tab says what is wrong with the list.
            let going = task.await.unwrap_or_default();
            let _ = this.update(cx, |app, cx| {
                app.comics.home = going;
                cx.notify();
            });
        })
        .detach();
    }

    /// From Home: the comic opens in the Comics tab.
    pub fn go_on_from_home(
        &mut self,
        going: &Going,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        // Not back to what was open there before.
        self.comics.left = None;
        self.navigate(Route::Comics, cx);
        match &going.from {
            From::File(comic) => {
                self.choose_section(Section::Mine, window, cx);
                self.open_comic(&comic.id, cx);
            }
            From::Bilibili(of) => {
                self.choose_section(Section::Bilibili, window, cx);
                // The user has not read yet what this is.
                if self.store.settings.comics_bilibili_noted {
                    self.go_on_with(of, cx);
                }
            }
        }
    }

    /// The comic asked for last is there, or cannot be read.
    pub fn comics_opened(&mut self) {
        let tab = &mut self.comics;
        (tab.opening, tab.returning, tab.left) = (false, false, None);
    }

    /// Leaving Comics for another tab.
    pub fn leave_comics(&mut self, cx: &mut Context<Self>) {
        let tab = &mut self.comics;
        if let Some(c) = &self.comic {
            tab.left = Some(c.comic.id.clone());
        }
        // One that is still being opened does not follow the user.
        (tab.opening, tab.returning) = (false, false);
        self.comic_opening = self.comic_opening.wrapping_add(1);
        self.comics.menu = None;
        self.leave_web(cx);
        self.leave_comic(cx);
        for (_, cover) in self.comics.covers.drain() {
            self.comic_retired.extend(cover.image);
        }
    }

    /// Reads the list again, after `first` is done.
    pub fn reload_comics(
        &mut self,
        first: Option<Box<dyn FnOnce() + Send>>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async move {
                    if let Some(first) = first {
                        first();
                    }
                    comics::list()
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                match list {
                    Ok(list) => {
                        app.comics.comics = list.comics;
                        app.comics.elsewhere = list.elsewhere;
                        if let Some(kept) = list.set_aside {
                            app.push_toast(
                                format!("The list of comics was damaged. It is kept as {kept}."),
                                cx,
                            );
                        }
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                app.comics.loaded = true;
                app.comics.covers.retain(|_, c| c.image.is_some());
                app.refresh_comic_cards(false, cx);
                app.make_comic_covers(cx);
            });
        })
        .detach();
    }

    /// What the shelf shows, after the list, search, filter or order changed.
    pub fn refresh_comic_cards(&mut self, to_top: bool, cx: &mut Context<Self>) {
        let find = self.comics.search.read(cx).value.clone();
        let tab = &mut self.comics;
        let languages = cards::languages(&tab.comics);
        tab.languages = languages
            .iter()
            .filter_map(|l| Lang::from_code(l))
            .collect();
        // The last comic in it is gone.
        tab.lang = tab.lang.filter(|l| tab.languages.contains(l));
        let lang = tab.lang.map(|l| l.tag());
        tab.cards = cards::cards(&tab.comics, &find, lang, tab.sort);
        tab.going = cards::continue_reading(&tab.comics, 4);
        if tab.series.is_some() && tab.open_series().is_none() {
            tab.series = None;
        }
        if to_top {
            tab.scroll_to = Some(ListOffset::default());
        }
        cx.notify();
    }

    /// Covers the cache has lost, or a backup came without. Archives that must
    /// be unpacked first get theirs when they are opened.
    fn make_comic_covers(&mut self, cx: &mut Context<Self>) {
        if self.comics.making_covers {
            return;
        }
        let all = self.comics.comics.clone();
        self.comics.making_covers = true;
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_executor()
                .spawn(async move {
                    hanstat::covers::clean();
                    all.into_iter()
                        .filter(comics::make_cover)
                        .map(|c| c.id)
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.comics.making_covers = false;
                for id in &made {
                    app.comics.covers.remove(id);
                }
                if !made.is_empty() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A cover for a place `width` screen pixels wide, as soon as it is read.
    pub fn comic_cover(
        &mut self,
        comic: &Comic,
        width: u32,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let id = &comic.id;
        let frame = self.comics.frame;
        let known = self.comics.covers.get_mut(id);
        let shown = match known {
            Some(cover) if cover.mark != comic.cover => {
                cover.used = frame;
                cover.width = width;
                cover.mark.clone_from(&comic.cover);
                if comic.cover.as_ref().is_some_and(|m| m.card) {
                    self.comic_retired.extend(cover.image.take());
                }
                cover.image.clone()
            }
            Some(cover) => {
                cover.used = frame;
                // One a little too small is not worth another decode.
                if cover.width * 10 >= width * 9 {
                    return cover.image.clone();
                }
                cover.width = width;
                cover.image.clone()
            }
            None => {
                let cover = Cover {
                    image: None,
                    mark: comic.cover.clone(),
                    width,
                    used: frame,
                };
                self.comics.covers.insert(id.to_owned(), cover);
                None
            }
        };
        let comic = comic.clone();
        cx.spawn(async move |this, cx| {
            let (id, mark) = (comic.id.clone(), comic.cover.clone());
            let image = cx
                .background_executor()
                .spawn(async move { read_cover(&comic, width) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(cover) = app.comics.covers.get_mut(&id) else {
                    return;
                };
                if cover.width == width && cover.mark == mark && image.is_some() {
                    app.comic_retired
                        .extend(std::mem::replace(&mut cover.image, image));
                    cx.notify();
                }
            });
        })
        .detach();
        shown
    }

    /// Lets covers go that were not on the screen for the longest time.
    pub fn trim_comic_covers(&mut self) {
        let covers = &mut self.comics.covers;
        if covers.len() <= COVERS {
            return;
        }
        let mut used: Vec<u64> = covers.values().map(|c| c.used).collect();
        used.sort_unstable_by(|a, b| b.cmp(a));
        // Never one that is on the screen now.
        let least = used[COVERS * 3 / 4].min(self.comics.frame.saturating_sub(1));
        let old: Vec<String> = covers
            .iter()
            .filter(|(_, c)| c.used <= least)
            .map(|(id, _)| id.clone())
            .collect();
        for id in old {
            let cover = self.comics.covers.remove(&id);
            self.comic_retired.extend(cover.and_then(|c| c.image));
        }
    }

    pub fn sort_comics(&mut self, sort: Sort, cx: &mut Context<Self>) {
        self.comics.sort = sort;
        self.store.settings.comics_sort = sort.tag().to_owned();
        let _ = self.store.settings.save();
        self.refresh_comic_cards(false, cx);
    }

    pub fn filter_comics(&mut self, lang: Option<Lang>, cx: &mut Context<Self>) {
        self.comics.lang = lang;
        self.refresh_comic_cards(false, cx);
    }

    pub fn open_comic_series(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        let tab = &mut self.comics;
        tab.menu = None;
        if key.is_some() {
            if tab.series.is_none() {
                tab.shelf_at = tab.scroll.logical_scroll_top();
            }
            tab.scroll_to = Some(ListOffset::default());
        } else {
            tab.scroll_to = Some(tab.shelf_at);
        }
        tab.series = key;
        cx.notify();
    }

    /// Escape on the shelf.
    pub fn comics_escape(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.comics.menu.take().is_some() {
            cx.notify();
        } else if self.comics.series.is_some() {
            self.open_comic_series(None, cx);
        } else {
            let search = self.comics.search.clone();
            search.update(cx, |s, cx| s.clear(window, cx));
            self.focus_handle.focus(window);
        }
    }

    pub fn pick_comics(&mut self, folder: bool, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new();
            let picked = if folder {
                dialog.pick_folder().await.map(|f| vec![f])
            } else {
                dialog
                    .add_filter("Comics", &comics::EXTENSIONS)
                    .pick_files()
                    .await
            };
            let paths = picked.into_iter().flatten();
            let paths: Vec<PathBuf> = paths.map(|f| f.path().to_owned()).collect();
            if !paths.is_empty() {
                let _ = this.update(cx, |app, cx| app.add_comics(paths, cx));
            }
        })
        .detach();
    }

    /// Adds comics where they are, one after the other in the background.
    /// Folders may hold several. A single one from elsewhere opens at once.
    pub fn add_comics(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.data_dir_moving.is_some() {
            self.push_toast(
                "Wait for the data folder move to finish before adding comics",
                cx,
            );
            return;
        }
        if self.comics.adding.is_some() {
            self.push_toast("Wait until the other comics are added", cx);
            return;
        }
        let on_shelf = self.route == Route::Comics && self.comic.is_none();
        self.comics.adding = Some((0, paths.len()));
        self.push_toast("Adding comics…", cx);
        let keep = self.store.settings.comics_keep_copies;
        cx.spawn(async move |this, cx| {
            let (mut errors, mut added) = (Vec::new(), Vec::new());
            let found = cx
                .background_executor()
                .spawn(async move {
                    let found = paths.iter().map(|p| comics::comics_at(p));
                    found.collect::<Vec<_>>()
                })
                .await;
            let mut files = Vec::new();
            for found in found {
                match found {
                    Ok(some) => files.extend(some),
                    Err(e) => errors.push(e),
                }
            }
            let of = files.len();
            for (n, path) in files.into_iter().enumerate() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let name = name.into_owned();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let (comic, new) = comics::add(&path, &mut |_, _| true)?;
                        if keep && !comic.copied {
                            comics::keep_copy(&comic, &mut |_, _| true)?;
                        }
                        Ok::<_, String>((comic, new))
                    })
                    .await;
                match result {
                    Ok((comic, new)) => added.push((comic, new)),
                    Err(e) => errors.push(format!("{name}: {e}")),
                }
                let _ = this.update(cx, |app, cx| {
                    app.comics.adding = Some((n + 1, of));
                    // The shelf fills while a large folder is read.
                    if (n + 1) % 8 == 0 && app.route == Route::Comics {
                        app.reload_comics(None, cx);
                    }
                    cx.notify();
                });
            }
            let _ = this.update(cx, |app, cx| {
                app.comics.adding = None;
                let failed = match errors.as_slice() {
                    [] => None,
                    [e] => Some(e.clone()),
                    [e, ..] => Some(format!("{} could not be added. {e}", errors.len())),
                };
                if let ([(comic, _)], None, false) = (added.as_slice(), &failed, on_shelf) {
                    app.toast = None;
                    app.open_comic(&comic.id, cx);
                    return;
                }
                // One toast shows at a time.
                let known = |a: &(Comic, comics::Added)| a.1 != comics::Added::New;
                let done = match added.as_slice() {
                    [] => None,
                    [one] if known(one) => {
                        Some(format!("“{}” was in Comics already.", one.0.title))
                    }
                    [one] => Some(format!("Added “{}”.", one.0.title)),
                    all if all.iter().all(known) => Some("They were in Comics already.".into()),
                    all => {
                        let new = all.iter().filter(|a| !known(a)).count();
                        Some(format!("Added {new} comics."))
                    }
                };
                if !added.is_empty() && app.route != Route::Comics {
                    app.navigate(Route::Comics, cx);
                } else {
                    app.reload_comics(None, cx);
                }
                let text: Vec<String> = done.into_iter().chain(failed).collect();
                app.push_toast(text.join(" "), cx);
            });
        })
        .detach();
    }

    // ----- one comic

    /// Changes comics in the list, then shows it again.
    fn change_comics(
        &mut self,
        ids: Vec<String>,
        change: fn(&hanstat_comics::store::Store, &str) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.comics.menu = None;
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move {
                    let store = shelf().store()?;
                    ids.iter().try_for_each(|id| change(&store, id))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = done {
                    app.push_toast(e, cx);
                }
                app.reload_comics(None, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub fn finish_comics(&mut self, ids: Vec<String>, finished: bool, cx: &mut Context<Self>) {
        if finished {
            self.change_comics(ids, |store, id| store.set_finished(id, true), cx);
        } else {
            self.change_comics(ids, |store, id| store.set_unread(id), cx);
        }
    }

    pub fn show_comic_details(&mut self, id: &str, missing: bool, cx: &mut Context<Self>) {
        self.comics.menu = None;
        let known = self.comics.get(id).cloned();
        let store = || shelf().store().and_then(|s| s.get(id)).ok().flatten();
        let Some(comic) = known.or_else(store) else {
            return;
        };
        let app = cx.weak_entity();
        let field = |hint: &'static str, value: String, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let pasted = app.clone();
                let mut field = TextInput::new(hint, None, cx).on_paste(move |item, _, cx| {
                    Given::copied(item).is_some_and(|given| {
                        let taken = pasted.update(cx, |app, cx| app.give_cover(given, cx));
                        taken.unwrap_or(false)
                    })
                });
                field.set_value(value);
                field
            })
        };
        let volume = series::volume_label(&comic.volume);
        let volume = if volume == "0" { String::new() } else { volume };
        let of = Of::Comic(Box::new(comic.clone()));
        let mark = comic.cover.clone().filter(|m| m.at > 0);
        let cover = cx.new(|cx| CoverPanel::new(of, mark, cx));
        cx.observe(&cover, |_, _, cx| cx.notify()).detach();
        self.let_go_of_covers(cx);
        self.comics.details = Some(Details {
            title: field("Title", comic.title.clone(), cx),
            series: field("Series", comic.series.clone(), cx),
            volume: field("Number", volume, cx),
            author: field("Author", comic.author.clone(), cx),
            cover,
            choosing: false,
            before: comic.clone(),
            about: comics::about(&comic),
            comic,
            missing,
            busy: None,
            error: None,
            other: None,
        });
        self.push_modal(ActiveModal::ComicDetails);
        cx.notify();
    }

    pub fn save_comic_details(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.comics.details.as_mut() else {
            return;
        };
        let (title, series, volume) = (
            d.title.read(cx).value.clone(),
            d.series.read(cx).value.clone(),
            d.volume.read(cx).value.clone(),
        );
        if let Err(e) = cards::rename(&mut d.comic, &title, &series, &volume) {
            d.error = Some(e);
            cx.notify();
            return;
        }
        d.author
            .read(cx)
            .value
            .trim()
            .clone_into(&mut d.comic.author);
        let choice = d.cover.read(cx).choice();
        let (comic, before) = (d.comic.clone(), d.before.clone());
        let shown = |c: &Comic| {
            let names = (c.title.clone(), c.series.clone(), c.volume.clone());
            (names, c.author.clone(), c.lang.clone(), c.right_to_left)
        };
        let (names, cover) = (shown(&comic) != shown(&before), !choice.is_same());
        self.close_active_modal(None, cx);
        if !names && !cover {
            return;
        }
        let said = if names {
            "Comic updated"
        } else {
            "Cover changed"
        };
        self.write_comic(comic, choice, cx);
        self.say_edited(said, EditUndo::comic(before, cover), cx);
    }

    pub fn write_comic(&mut self, mut comic: Comic, cover: Choice, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move {
                    // Without a new choice another device may have made one.
                    comic.cover = cover.settle()?;
                    comics::save_details(&comic)?;
                    if let Ok(Some(now)) = shelf().store().and_then(|s| s.get(&comic.id)) {
                        comics::make_cover(&now);
                    }
                    Ok::<(), String>(())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = done {
                    app.push_toast(e, cx);
                }
                app.reload_comics(None, cx);
            });
        })
        .detach();
    }

    /// Does something that takes a while for the comic in the dialog.
    fn work_on_comic<T: Send + 'static>(
        &mut self,
        busy: &'static str,
        work: impl FnOnce(&Comic) -> Result<T, String> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self.comics.details.as_mut().filter(|d| d.busy.is_none()) else {
            return;
        };
        (d.busy, d.error) = (Some(busy), None);
        let comic = d.comic.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let id = comic.id.clone();
            let (done, now) = cx
                .background_executor()
                .spawn(async move {
                    let done = work(&comic);
                    let now = shelf().store().and_then(|s| s.get(&comic.id));
                    (done, now.ok().flatten())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(d) = app.comics.details.as_mut().filter(|d| d.comic.id == id) {
                    d.busy = None;
                    if let Some(now) = now {
                        d.about = comics::about(&now);
                        (d.comic.location, d.comic.copied) = (now.location, now.copied);
                        (d.comic.text, d.comic.pages) = (now.text, now.pages);
                    }
                    d.error = done.as_ref().err().cloned();
                } else if let Err(e) = &done {
                    app.push_toast(e.clone(), cx);
                }
                app.reload_comics(None, cx);
                if let Ok(done) = done {
                    then(app, done, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn keep_comic_copy(&mut self, cx: &mut Context<Self>) {
        self.work_on_comic(
            "Copying…",
            |comic| comics::keep_copy(comic, &mut |_, _| true),
            |app, _, cx| app.push_toast("夜读 keeps its own copy now", cx),
            cx,
        );
    }

    /// `path` instead of the file that is gone. `force` when the user wants
    /// it although it is another comic.
    pub fn find_comic_again(&mut self, path: PathBuf, force: bool, cx: &mut Context<Self>) {
        let at = path.clone();
        self.work_on_comic(
            "Looking at the file…",
            move |comic| comics::find_again(&comic.id, &at, force),
            move |app, same, cx| {
                let Some(d) = app.comics.details.as_mut() else {
                    return;
                };
                if same {
                    (d.missing, d.other) = (false, None);
                    app.push_toast("Found. Your place is kept.", cx);
                } else {
                    d.other = Some(path);
                }
            },
            cx,
        );
    }

    /// Lets the user show where a comic is now; a folder if it was one.
    pub fn pick_comic_again(&mut self, cx: &mut Context<Self>) {
        let folder = |d: &Details| d.comic.kind == "folder";
        let folder = self.comics.details.as_ref().is_some_and(folder);
        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new();
            let picked = if folder {
                dialog.pick_folder().await
            } else {
                let kinds = [&comics::EXTENSIONS[..], &["epub"]].concat();
                dialog.add_filter("Comics", &kinds).pick_file().await
            };
            if let Some(file) = picked {
                let path = file.path().to_owned();
                let _ = this.update(cx, |app, cx| app.find_comic_again(path, false, cx));
            }
        })
        .detach();
    }

    pub fn pick_comic_text(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new().add_filter("Mokuro text", &["mokuro"]);
            let Some(file) = dialog.pick_file().await else {
                return;
            };
            let path = file.path().to_owned();
            let _ = this.update(cx, |app, cx| {
                app.work_on_comic(
                    "Adding the text…",
                    move |comic| comics::add_text(comic, &path),
                    |app, pages, cx| {
                        app.push_toast(format!("Text added for {}", cards::pages(pages)), cx);
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    /// Asks before comics are taken off the list.
    pub fn ask_to_remove_comics(&mut self, ids: &[String], cx: &mut Context<Self>) {
        self.comics.menu = None;
        let comics: Vec<Comic> = ids
            .iter()
            .filter_map(|id| self.comics.get(id).cloned())
            .collect();
        if comics.is_empty() {
            return;
        }
        self.comics.removing = Some(Removing { comics });
        self.push_modal(ActiveModal::RemoveComics);
        cx.notify();
    }

    pub fn remove_comics(&mut self, cx: &mut Context<Self>) {
        let Some(Removing { comics }) = self.comics.removing.take() else {
            return;
        };
        self.close_active_modal(None, cx);
        if let Some(left) = &self.comics.left
            && comics.iter().any(|c| c.id == *left)
        {
            self.comics.left = None;
        }
        cx.spawn(async move |this, cx| {
            let n = comics.len();
            let done = cx
                .background_executor()
                .spawn(async move { comics.iter().try_for_each(|c| shelf().remove(&c.id)) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.push_toast(
                    match (done, n) {
                        (Err(e), _) => e,
                        (Ok(()), 1) => "Removed the comic".into(),
                        (Ok(()), n) => format!("Removed {n} comics"),
                    },
                    cx,
                );
                app.reload_comics(None, cx);
            });
        })
        .detach();
    }

    /// Shows a comic's file in the system's file manager.
    pub fn reveal_comic(&mut self, id: &str, cx: &mut Context<Self>) {
        self.comics.menu = None;
        cx.notify();
        let Some(comic) = self.comics.get(id) else {
            return;
        };
        let path = shelf().path(&comic.location);
        if !path.exists() {
            let id = id.to_owned();
            self.show_comic_details(&id, true, cx);
            return;
        }
        cx.reveal_path(&path);
    }
}
