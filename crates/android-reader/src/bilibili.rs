//! Bilibili Manga on Android. What is looked at, what the pages are told and
//! what they say are `hanstat_comics::bilibili`, as on the desktop; Kotlin has
//! the browsers and draws.

use crate::ReaderError;
use crate::comic_files::ComicShelf;
use hanstat_comics::bilibili::{
    self, Browse, Card, Choice, Do, Going, Group, Next, Order, Place, Read, Reader, Row, Said,
    Screen, Shows, Theme,
    words::{Mark, Told},
};
use hanstat_comics::shelf::Shelf;
use hanstat_comics::store::SiteChapter;
use std::sync::{Arc, Mutex, MutexGuard};

fn failed(detail: String) -> ReaderError {
    ReaderError::Open { detail }
}

fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_millis() as i64)
}

fn locked<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

// ----------------------------------------------------------- plain things

#[derive(Clone, Debug, uniffi::Record)]
pub struct BiliTheme {
    pub dark: bool,
    pub desk: String,
    pub page: String,
    pub bar: String,
    pub surface: String,
    pub text: String,
    pub subtle: String,
    pub muted: String,
    pub border: String,
    pub accent: String,
    pub on_accent: String,
}

impl From<BiliTheme> for Theme {
    fn from(t: BiliTheme) -> Self {
        Theme {
            dark: t.dark,
            desk: t.desk,
            page: t.page,
            bar: t.bar,
            surface: t.surface,
            text: t.text,
            subtle: t.subtle,
            muted: t.muted,
            border: t.border,
            accent: t.accent,
            on_accent: t.on_accent,
        }
    }
}

/// Runs before a page's own scripts. Without a theme: for the page that is
/// never on the screen.
#[uniffi::export]
pub fn bili_script(theme: Option<BiliTheme>) -> String {
    let theme = theme.map(Theme::from);
    let role = match theme {
        None => bilibili::Role::Hidden,
        Some(_) => bilibili::Role::Shown,
    };
    bilibili::script(role, theme.as_ref())
}

/// For the site's own pages in the Web section: the colours, nothing else.
#[uniffi::export]
pub fn bili_colors(theme: BiliTheme) -> String {
    bilibili::script(bilibili::Role::Site, Some(&theme.into()))
}

/// Puts other colours on a page that is open.
#[uniffi::export]
pub fn bili_theme_script(theme: BiliTheme) -> String {
    Do::Theme(theme.into()).script()
}

#[uniffi::export]
pub fn bili_sign_in_url() -> String {
    bilibili::SIGN_IN.to_owned()
}

#[uniffi::export]
pub fn bili_is_signed_in_at(url: String) -> bool {
    bilibili::is_signed_in_at(&url)
}

/// A picture of the site, about this many pixels wide.
#[uniffi::export]
pub fn bili_picture_url(url: String, width: u32) -> Option<String> {
    bilibili::picture_url(&url, width)
}

#[uniffi::export]
pub fn bili_chapter_url(comic: String, chapter: String) -> String {
    bilibili::chapter_url(&comic, &chapter)
}

/// Whether an address is that of a chapter.
#[uniffi::export]
pub fn bili_is_chapter(url: String) -> bool {
    matches!(bilibili::place(&url), Some(Place::Chapter { .. }))
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum BiliScreen {
    Home,
    Ranking { list: String },
    Updates,
    Categories,
    Shelf,
    Search { words: String },
    Comic { id: String },
}

impl From<BiliScreen> for Screen {
    fn from(s: BiliScreen) -> Self {
        match s {
            BiliScreen::Home => Screen::Home,
            BiliScreen::Ranking { list } => Screen::Ranking(list),
            BiliScreen::Updates => Screen::Updates,
            BiliScreen::Categories => Screen::Categories,
            BiliScreen::Shelf => Screen::Shelf,
            BiliScreen::Search { words } => Screen::Search(words),
            BiliScreen::Comic { id } => Screen::Comic(id),
        }
    }
}

impl From<&Screen> for BiliScreen {
    fn from(s: &Screen) -> Self {
        match s.clone() {
            Screen::Home => BiliScreen::Home,
            Screen::Ranking(list) => BiliScreen::Ranking { list },
            Screen::Updates => BiliScreen::Updates,
            Screen::Categories => BiliScreen::Categories,
            Screen::Shelf => BiliScreen::Shelf,
            Screen::Search(words) => BiliScreen::Search { words },
            Screen::Comic(id) => BiliScreen::Comic { id },
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BiliCard {
    pub id: String,
    pub title: String,
    pub cover: String,
    pub note: String,
    pub author: String,
    pub tags: Vec<String>,
    pub summary: String,
    pub wide: Option<String>,
}

impl From<&Card> for BiliCard {
    fn from(c: &Card) -> Self {
        let c = c.clone();
        Self {
            id: c.id,
            title: c.title,
            cover: c.cover,
            note: c.note,
            author: c.author,
            tags: c.tags,
            summary: c.summary,
            wide: c.wide,
        }
    }
}

fn cards(all: &[Card]) -> Vec<BiliCard> {
    all.iter().map(BiliCard::from).collect()
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BiliGroup {
    pub name: String,
    /// The ranking with all of them, where there is one.
    pub ranking: Option<String>,
    pub cards: Vec<BiliCard>,
}

/// `value` is the site's word, `label` 夜读's.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BiliOption {
    pub value: String,
    pub label: String,
}

fn options(all: &[(String, String)]) -> Vec<BiliOption> {
    let option = |(value, label): (String, String)| BiliOption { value, label };
    all.iter().cloned().map(option).collect()
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BiliChoice {
    pub name: String,
    pub options: Vec<BiliOption>,
    pub chosen: u32,
}

impl From<&Choice> for BiliChoice {
    fn from(c: &Choice) -> Self {
        Self {
            name: c.name.clone(),
            options: options(&c.options),
            chosen: c.chosen as u32,
        }
    }
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum BiliShows {
    Home {
        featured: Vec<BiliCard>,
        popular: Vec<BiliGroup>,
        more: Vec<BiliGroup>,
    },
    Cards {
        choices: Vec<BiliChoice>,
        cards: Vec<BiliCard>,
    },
    Comic {
        card: BiliCard,
        /// `Updating · 30 chapters`
        state: String,
        schedule: String,
        followed: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum BiliMark {
    Person,
    Lock,
    Region,
    Warning,
}

/// A message in place of what was asked for.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct BiliTold {
    pub mark: BiliMark,
    pub title: String,
    pub why: String,
    pub sign_in: bool,
    pub again: bool,
}

impl From<Told> for BiliTold {
    fn from(t: Told) -> Self {
        Self {
            mark: match t.mark {
                Mark::Person => BiliMark::Person,
                Mark::Lock => BiliMark::Lock,
                Mark::Region => BiliMark::Region,
                Mark::Warning => BiliMark::Warning,
            },
            title: t.title.to_owned(),
            why: t.why,
            sign_in: t.sign_in,
            again: t.again,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BiliView {
    pub screen: BiliScreen,
    pub tab: BiliScreen,
    pub shows: Option<BiliShows>,
    pub problem: Option<BiliTold>,
    pub loading: bool,
    /// The site did not answer; this is from the last visit.
    pub behind: bool,
    pub signed_in: Option<bool>,
    pub can_go_back: bool,
}

/// What to tell the page out of sight.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum BiliOrder {
    Load { url: String },
    Run { script: String },
}

impl From<Order> for BiliOrder {
    fn from(o: Order) -> Self {
        match o {
            Order::Load(url) => BiliOrder::Load { url },
            Order::Run(script) => BiliOrder::Run { script },
        }
    }
}

/// What the user can press on a page of the site.
#[derive(Clone, Debug, uniffi::Enum)]
pub enum BiliPress {
    Chapter { n: u32 },
    Filter { group: u32, n: u32 },
    Day { n: u32 },
    Follow { yes: bool },
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum BiliRead {
    Not,
    Partly { part: f32 },
    Done,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BiliRow {
    pub number: String,
    pub name: String,
    pub locked: bool,
    pub read: BiliRead,
    pub new: bool,
}

impl From<&Row> for BiliRow {
    fn from(r: &Row) -> Self {
        Self {
            number: r.number(),
            name: r.chapter.name.clone(),
            locked: r.chapter.locked,
            read: match r.read {
                Read::Not => BiliRead::Not,
                Read::Partly(part) => BiliRead::Partly { part },
                Read::Done => BiliRead::Done,
                Read::Unavailable => BiliRead::Unavailable,
            },
            new: r.new,
        }
    }
}

/// The chapters of the comic on the screen.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BiliChapters {
    pub rows: Vec<BiliRow>,
    /// The one to go on with, and what its button says.
    pub on: u32,
    pub button: String,
    pub begun: bool,
}

/// A comic to go on with.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BiliGoing {
    pub comic: String,
    pub title: String,
    pub cover: String,
    pub note: String,
    pub chapter: String,
    pub finished: bool,
    pub page: u32,
    pub part: f32,
}

impl From<Going> for BiliGoing {
    fn from(g: Going) -> Self {
        Self {
            note: g.note(),
            comic: g.comic.id,
            title: g.comic.title,
            cover: g.comic.cover,
            chapter: g.chapter.id,
            finished: g.chapter.finished,
            page: g.chapter.page,
            part: g.chapter.part,
        }
    }
}

/// Where to begin in a chapter.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BiliPlace {
    pub url: String,
    pub page: u32,
    pub part: f32,
}

// ---------------------------------------------------------------- browsing

/// What a message of the page out of sight led to.
#[derive(Clone, Debug, uniffi::Record)]
pub struct BiliHeard {
    pub order: Option<BiliOrder>,
    /// The address of the chapter that was pressed.
    pub open: Option<String>,
    /// A page arrived: [`BiliBrowse::view`] has changed.
    pub page: bool,
}

#[derive(Default)]
struct Looking {
    browse: Browse,
    known: Vec<SiteChapter>,
    rows: Vec<Row>,
    on: usize,
}

#[derive(uniffi::Object)]
pub struct BiliBrowse {
    shelf: Arc<Shelf>,
    state: Mutex<Looking>,
}

#[uniffi::export]
impl ComicShelf {
    pub fn bili_browse(&self) -> Arc<BiliBrowse> {
        Arc::new(BiliBrowse {
            shelf: Arc::clone(&self.0),
            state: Mutex::new(Looking {
                browse: Browse::new(self.0.site_lists()),
                ..Looking::default()
            }),
        })
    }

    /// On a screen higher than wide, one page is shown at a time.
    pub fn bili_reader(
        &self,
        comic: String,
        title: String,
        at: BiliPlace,
        portrait: bool,
    ) -> Arc<BiliReader> {
        let at = Some((at.page, at.part));
        Arc::new(BiliReader {
            shelf: Arc::clone(&self.0),
            state: Mutex::new(Reader::new(&comic, &title, at, portrait, now())),
        })
    }
}

#[uniffi::export]
impl BiliBrowse {
    pub fn view(&self) -> BiliView {
        let state = locked(&self.state);
        let b = &state.browse;
        let group = |g: &Group, ranking: Option<String>| BiliGroup {
            name: g.name.clone(),
            ranking,
            cards: cards(&g.cards),
        };
        BiliView {
            screen: b.screen().into(),
            tab: b.tab().into(),
            shows: b.shows().and_then(|shows| match shows {
                Shows::Home {
                    featured,
                    popular,
                    more,
                } => Some(BiliShows::Home {
                    featured: cards(featured),
                    popular: popular
                        .iter()
                        .enumerate()
                        .map(|(n, g)| group(g, Some(shows.popular_ranking(n).to_owned())))
                        .collect(),
                    more: more.iter().map(|g| group(g, None)).collect(),
                }),
                Shows::List(list) => Some(BiliShows::Cards {
                    choices: list.choices.iter().map(BiliChoice::from).collect(),
                    cards: cards(&list.cards),
                }),
                Shows::Comic(comic) => Some(BiliShows::Comic {
                    card: (&comic.card).into(),
                    state: comic.state(),
                    schedule: comic.schedule.clone(),
                    followed: comic.followed,
                }),
                Shows::Notice(_) | Shows::Nothing => None,
            }),
            problem: b.problem().map(|p| p.told().into()),
            loading: b.is_loading(),
            behind: b.is_behind(),
            signed_in: b.signed_in(),
            can_go_back: b.can_go_back(),
        }
    }

    /// The site's own page of what is on the screen.
    pub fn original(&self) -> String {
        locked(&self.state).browse.screen().url()
    }

    pub fn go(&self, screen: BiliScreen) -> Option<BiliOrder> {
        let order = locked(&self.state).browse.go(screen.into(), now());
        order.map(BiliOrder::from)
    }

    pub fn back(&self) -> Option<BiliOrder> {
        locked(&self.state).browse.back(now()).map(BiliOrder::from)
    }

    /// The screen comes into view again.
    pub fn enter(&self) -> Option<BiliOrder> {
        locked(&self.state).browse.enter(now()).map(BiliOrder::from)
    }

    pub fn again(&self) -> BiliOrder {
        locked(&self.state).browse.again(now()).into()
    }

    /// Nothing is to be told while the page it is on is still on its way.
    pub fn press(&self, what: BiliPress) -> Option<BiliOrder> {
        let what = match what {
            BiliPress::Chapter { n } => Do::Chapter(n as usize),
            BiliPress::Filter { group, n } => Do::Filter(group as usize, n as usize),
            BiliPress::Day { n } => Do::Day(n as usize),
            BiliPress::Follow { yes } => Do::Follow(yes),
        };
        let order = locked(&self.state).browse.press(what, now());
        order.map(BiliOrder::from)
    }

    pub fn more(&self) -> Option<BiliOrder> {
        locked(&self.state).browse.more(now()).map(BiliOrder::from)
    }

    /// `json` comes from the page and is not to be trusted.
    pub fn hear(&self, json: String) -> Option<BiliHeard> {
        match bilibili::message(&json)? {
            Said::Page(page) => {
                let order = locked(&self.state).browse.said(*page, now());
                Some(BiliHeard {
                    order: order.map(BiliOrder::from),
                    open: None,
                    page: true,
                })
            }
            Said::Open(url) => Some(BiliHeard {
                order: None,
                open: Some(url),
                page: false,
            }),
            _ => None,
        }
    }

    pub fn arrived(&self, url: String) {
        locked(&self.state).browse.arrived(&url);
    }

    pub fn failed(&self, why: String) {
        locked(&self.state).browse.failed(why);
    }

    /// Whether something is still awaited; to be asked now and then.
    pub fn waits(&self) -> bool {
        let mut state = locked(&self.state);
        state.browse.check(now());
        state.browse.is_loading()
    }

    pub fn account_changed(&self) -> BiliOrder {
        locked(&self.state).browse.account_changed(now()).into()
    }

    /// The page out of sight is gone.
    pub fn closed(&self) {
        locked(&self.state).browse.closed();
    }

    /// Remembers the comic on the screen (blocking).
    pub fn visited(&self) -> Result<(), ReaderError> {
        let Some(comic) = locked(&self.state).browse.visited() else {
            return Ok(());
        };
        let store = self.shelf.store().map_err(failed)?;
        let before = bilibili::visit(&store, &comic).map_err(failed)?;
        locked(&self.state).browse.saw(&comic.id, before);
        Ok(())
    }

    /// Comics to go on with (blocking).
    pub fn going(&self) -> Result<Vec<BiliGoing>, ReaderError> {
        if !self.shelf.has_store() {
            return Ok(Vec::new());
        }
        let store = self.shelf.store().map_err(failed)?;
        let going = bilibili::going(&store, 12).map_err(failed)?;
        Ok(going.into_iter().map(BiliGoing::from).collect())
    }

    /// The chapters of the comic on the screen, with what was read (blocking).
    pub fn chapters(&self) -> Result<Option<BiliChapters>, ReaderError> {
        let id = match locked(&self.state).browse.comic() {
            Some(comic) => comic.card.id.clone(),
            None => return Ok(None),
        };
        let store = self.shelf.store().map_err(failed)?;
        let known = store.site_chapters(bilibili::SITE, &id).map_err(failed)?;
        let state = &mut *locked(&self.state);
        (state.rows, state.on) = state.browse.chapters(&known, now());
        state.known = known;
        let begun = state.known.iter().any(|k| k.page > 0 || k.finished);
        let on = state.rows.get(state.on);
        Ok(Some(BiliChapters {
            button: on.map_or_else(|| "Read".to_owned(), |r| r.button(begun)),
            rows: state.rows.iter().map(BiliRow::from).collect(),
            on: state.on as u32,
            begun,
        }))
    }

    /// Which chapters are meant by what was typed.
    pub fn find(&self, typed: String) -> Vec<u32> {
        let state = locked(&self.state);
        let rows = state.rows.iter().enumerate();
        let found = rows.filter(|r| r.1.is_found(&typed));
        found.map(|r| r.0 as u32).collect()
    }

    /// Where a chapter begins that was opened before; others have to be
    /// pressed.
    pub fn place(&self, n: u32) -> Option<BiliPlace> {
        let state = locked(&self.state);
        let id = state.rows.get(n as usize)?.id.clone()?;
        let comic = &state.browse.comic()?.card.id;
        let known = state.known.iter().find(|k| k.id == id)?;
        let from_start = known.finished;
        Some(BiliPlace {
            url: bilibili::chapter_url(comic, &id),
            page: if from_start { 1 } else { known.page },
            part: if from_start { 0.0 } else { known.part },
        })
    }

    /// Marks a chapter read or unread, opened before or not (blocking).
    pub fn mark_read(&self, n: u32, read: bool) -> Result<(), ReaderError> {
        let state = locked(&self.state);
        let row = state.rows.get(n as usize).cloned();
        let (Some(comic), Some(row)) = (state.browse.comic(), row) else {
            return Ok(());
        };
        let id = comic.card.id.clone();
        drop(state);
        let store = self.shelf.store().map_err(failed)?;
        bilibili::mark(&store, &id, &row, read).map_err(failed)
    }

    /// Takes a comic out of the reading history.
    pub fn forget(&self, comic: String) -> Result<(), ReaderError> {
        let store = self.shelf.store().map_err(failed)?;
        locked(&self.state).browse.forget_comic(&comic);
        let done = store.forget_site_comic(bilibili::SITE, &comic);
        done.map_err(failed)
    }
}

// --------------------------------------------------------------- a chapter

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BiliSetting {
    pub name: String,
    pub label: String,
    pub options: Vec<BiliOption>,
    pub chosen: Option<u32>,
    /// The comic allows only the chosen one.
    pub fixed: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BiliListed {
    pub label: String,
    pub locked: bool,
}

/// The open chapter, as it is to be shown.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BiliReading {
    pub comic: String,
    pub title: String,
    /// `Bilibili · chapter 12`
    pub place: String,
    /// The comic with its chapter, for cards and saved words.
    pub source: String,
    pub name: String,
    pub page: u32,
    pub part: f32,
    pub pages: u32,
    pub right_to_left: bool,
    pub strip: bool,
    /// The first picture is drawn.
    pub shown: bool,
    pub prev: bool,
    pub next: bool,
    pub at_end: bool,
    /// The card after the last page.
    pub ended: bool,
    pub end_name: String,
    pub summary: String,
    /// What stands in the way.
    pub told: Option<BiliTold>,
    /// The site's own choices for a locked chapter are to be seen.
    pub site_asks: bool,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BiliNext {
    pub run: Vec<String>,
    pub reload: bool,
}

impl From<Next> for BiliNext {
    fn from(n: Next) -> Self {
        Self {
            run: n.run,
            reload: n.reload,
        }
    }
}

/// What the user does in a chapter.
#[derive(Clone, Debug, uniffi::Enum)]
pub enum BiliTurn {
    /// Pages on, or back when below 0.
    Step {
        by: i32,
    },
    /// To a side of the screen.
    Side {
        right: bool,
    },
    Go {
        page: u32,
    },
    Chapter {
        next: bool,
    },
    OpenChapter {
        n: u32,
    },
    AskChapters,
    AskSettings,
    Choose {
        name: String,
        option: String,
    },
}

#[derive(uniffi::Object)]
pub struct BiliReader {
    shelf: Arc<Shelf>,
    state: Mutex<Reader>,
}

#[uniffi::export]
impl BiliReader {
    /// `None`: not a message of ours.
    pub fn hear(&self, json: String) -> Option<BiliNext> {
        let said = bilibili::message(&json)?;
        let mut state = locked(&self.state);
        let next = match said {
            Said::Read(reading) => state.said(*reading, now()),
            Said::Chapters(list, open) => {
                state.heard(list, open);
                Next::default()
            }
            Said::Settings(settings) => {
                state.settings = settings;
                Next::default()
            }
            Said::Page(_) | Said::Open(_) | Said::Click(..) => return None,
        };
        Some(next.into())
    }

    /// To be asked now and then until the chapter is shown.
    pub fn check(&self) -> BiliNext {
        locked(&self.state).check(now()).into()
    }

    pub fn reading(&self) -> BiliReading {
        let state = locked(&self.state);
        let gate = state.gate(now());
        let site_asks = gate == Some(bilibili::Gate::Locked);
        BiliReading {
            comic: state.comic.clone(),
            title: state.title.clone(),
            place: state.now.place_name(),
            source: state.source_name(),
            name: state.now.number().1,
            page: state.now.at().0,
            part: state.now.at().1,
            right_to_left: state.is_right_to_left(),
            pages: state.now.pages,
            strip: state.now.strip,
            shown: state.is_shown(),
            prev: state.now.prev,
            next: state.now.next,
            at_end: state.at_end(),
            ended: state.shows_end(),
            end_name: state.now.end_name(),
            summary: state.summary(),
            told: gate
                .filter(|_| !site_asks)
                .map(|g| g.told("chapter").into()),
            site_asks,
            url: state.url(),
        }
    }

    pub fn chapters(&self) -> Vec<BiliListed> {
        let state = locked(&self.state);
        let listed = |(label, locked): &(String, bool)| BiliListed {
            label: label.clone(),
            locked: *locked,
        };
        state.chapters.iter().map(listed).collect()
    }

    /// Which of the chapters is open.
    pub fn open(&self) -> Option<u32> {
        locked(&self.state).open.map(|n| n as u32)
    }

    pub fn settings(&self) -> Vec<BiliSetting> {
        let state = locked(&self.state);
        let setting = |s: &bilibili::Setting| BiliSetting {
            name: s.name.clone(),
            label: s.label.clone(),
            options: options(&s.options),
            chosen: s.chosen.map(|n| n as u32),
            fixed: s.fixed,
        };
        state.settings.iter().map(setting).collect()
    }

    /// The script that does it, if there is something to do in the page.
    pub fn turn(&self, what: BiliTurn) -> Option<String> {
        let mut state = locked(&self.state);
        let what = match what {
            BiliTurn::Step { by } => return state.step(by),
            BiliTurn::Side { right } => return state.side(right),
            BiliTurn::Go { page } => Do::Go(page, 0.0),
            BiliTurn::Chapter { next } => Do::NextChapter(next),
            BiliTurn::OpenChapter { n } => Do::OpenChapter(n as usize),
            BiliTurn::AskChapters => Do::AskChapters,
            BiliTurn::AskSettings => Do::AskSettings,
            BiliTurn::Choose { name, option } => Do::Choose(name, option),
        };
        Some(what.script())
    }

    pub fn looked_up(&self) {
        locked(&self.state).looked_up(now());
    }

    pub fn reloading(&self) {
        locked(&self.state).reloading(now());
    }

    /// Writes down where the user is, when that has changed enough or the
    /// chapter is left (blocking).
    pub fn save(&self, leaving: bool) -> Result<(), ReaderError> {
        let place = {
            let mut state = locked(&self.state);
            match leaving {
                true => state.last_place(now()),
                false => state.progress(now()),
            }
        };
        let Some(place) = place else { return Ok(()) };
        let store = self.shelf.store().map_err(failed)?;
        store.read_site_chapter(&place).map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comic_is_found_read_and_gone_on_with() {
        let dir = std::env::temp_dir().join(format!("yedu-bili-{}", std::process::id()));
        let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
        std::fs::create_dir_all(dir.join("data")).unwrap();
        let shelf = ComicShelf::new(at("data"), at("cache"));
        let browse = shelf.bili_browse();
        assert!(browse.going().unwrap().is_empty());
        let screen = || BiliScreen::Comic { id: "24442".into() };
        assert!(matches!(
            browse.go(screen()),
            Some(BiliOrder::Load { url }) if url.ends_with("/detail/mc24442")
        ));
        let html = r#"<div class="manga-info"><h1 class="manga-title">非人哉</h1></div>
            <div class="episode-list"><div class="list-data">
            <button class="list-item"><span class="short-title">001</span><span class="title">一</span></button>
            <button class="list-item"><span class="short-title">002</span><span class="title">二</span></button>
            </div></div>"#;
        let url = "https://manga.bilibili.com/detail/mc24442";
        let page = serde_json::json!({"k": "page", "url": url, "user": false, "html": html});
        let heard = browse.hear(page.to_string()).unwrap();
        assert!(heard.page && heard.order.is_none());
        browse.visited().unwrap();
        let chapters = browse.chapters().unwrap().unwrap();
        assert_eq!(chapters.rows.len(), 2);
        assert_eq!(chapters.button, "Read · chapter 1");
        assert!(browse.place(0).is_none());
        assert_eq!(browse.find("2".into()), [1]);

        let begin = BiliPlace {
            url: String::new(),
            page: 1,
            part: 0.0,
        };
        let reader = shelf.bili_reader("24442".into(), "非人哉".into(), begin, true);
        let read = serde_json::json!({
            "k": "read", "url": "https://manga.bilibili.com/mc24442/209070",
            "comic": "非人哉", "chapter": "第 001 话 一", "page": 3, "pages": 10,
            "strip": false, "ready": true, "next": true,
        });
        assert!(!reader.hear(read.to_string()).unwrap().reload);
        let reading = reader.reading();
        assert_eq!((reading.page, reading.shown), (3, true));
        assert_eq!(reading.place, "Bilibili · chapter 1");
        reader.save(false).unwrap();

        let chapters = browse.chapters().unwrap().unwrap();
        assert_eq!(chapters.rows[0].read, BiliRead::Partly { part: 0.3 });
        assert_eq!(chapters.button, "Continue · chapter 1");
        assert_eq!(browse.place(0).unwrap().page, 3);
        let going = browse.going().unwrap();
        assert_eq!((going.len(), going[0].page), (1, 3));
        browse.mark_read(0, true).unwrap();
        assert_eq!(browse.chapters().unwrap().unwrap().on, 1);
        browse.forget("24442".into()).unwrap();
        assert!(browse.going().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
