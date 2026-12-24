//! What the user looks at on Bilibili Manga, and what the two pages behind it
//! are told: one out of sight that brings the lists, and one with the open
//! chapter. Both apps run this; it holds no window and no clock.

use super::{
    Comic, Do, Gate, Page, Place, Read, Reading, Row, SHELF, SITE, Setting, Shows, categories_url,
    comic_url, lists::Lists, place, ranking_url, rows, search_url, updates_url,
};
use crate::store::{SiteChapter, SiteComic, Store};
use std::collections::HashMap;
use std::path::PathBuf;

/// A list this old is asked for again.
const FRESH: i64 = 10 * 60 * 1000;
const KEPT: usize = 30;
/// The site has not answered by then.
const PATIENCE: i64 = 25_000;
/// A chapter without a picture by then has something to say, or failed.
const BLANK: i64 = 12_000;
/// Panels of the site come and go while it loads.
const SETTLED: i64 = 900;
/// Nobody reads one picture for longer.
const PAUSE: i64 = 2 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Screen {
    Home,
    Ranking(String),
    Updates,
    Categories,
    Shelf,
    Search(String),
    Comic(String),
}

impl Screen {
    pub fn url(&self) -> String {
        match self {
            Screen::Home => super::HOME.to_owned(),
            Screen::Ranking(list) => ranking_url(list),
            Screen::Updates => updates_url(),
            Screen::Categories => categories_url(),
            Screen::Shelf => SHELF.to_owned(),
            Screen::Search(words) => search_url(words),
            Screen::Comic(id) => comic_url(id),
        }
    }

    /// Whether a page that arrived is this one.
    pub(super) fn is(&self, url: &str) -> bool {
        let first = |u: &str| {
            let u = u.split(['?', '#']).next().unwrap_or_default();
            u.trim_end_matches('/')
                .split('/')
                .nth(3)
                .unwrap_or_default()
                .to_owned()
        };
        match self {
            Screen::Comic(id) => place(url) == Some(Place::Comic(id.clone())),
            Screen::Ranking(_) => url.trim_end_matches('/') == self.url(),
            Screen::Search(_) => {
                let words = |u: &str| {
                    let q = u.split_once("keyword=")?.1;
                    Some(q.split('&').next()?.replace('+', "%20").to_lowercase())
                };
                words(url) == words(&self.url())
            }
            _ => first(url) == first(&self.url()),
        }
    }

    /// One of the tabs, where the way back ends.
    pub fn is_tab(&self) -> bool {
        !matches!(self, Screen::Search(_) | Screen::Comic(_))
    }
}

/// Why a screen has nothing to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    SignIn,
    /// The browser could not get the page.
    NoAnswer(String),
    /// The site's own words.
    Said(Gate),
    /// 夜读 no longer knows this page.
    Changed,
}

/// What to tell the page out of sight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Load(String),
    Run(String),
}

struct Kept {
    shows: Shows,
    url: String,
    at: i64,
}

pub struct Browse {
    /// The way here; never empty.
    way: Vec<Screen>,
    kept: HashMap<Screen, Kept>,
    /// What is awaited, and since when.
    asked: Option<(Screen, i64)>,
    /// What the page out of sight is on.
    at: Option<Screen>,
    /// Pressed before its page was there.
    then: Option<(Screen, Do, Option<Meant>)>,
    signed_in: Option<bool>,
    problem: Option<Problem>,
    /// What is shown could not be loaded again.
    behind: bool,
    lists: Lists,
    /// Cards there were when more were asked for.
    more_at: usize,
    /// How many chapters a comic had when it was last visited before.
    seen: HashMap<String, usize>,
}

impl Default for Browse {
    fn default() -> Self {
        Self {
            way: vec![Screen::Home],
            kept: HashMap::new(),
            asked: None,
            at: None,
            then: None,
            signed_in: None,
            problem: None,
            behind: false,
            lists: Lists::default(),
            more_at: 0,
            seen: HashMap::new(),
        }
    }
}

impl Browse {
    /// `lists`: where the last lists are kept.
    pub fn new(lists: PathBuf) -> Self {
        Self {
            lists: Lists::new(lists),
            ..Self::default()
        }
    }

    pub fn screen(&self) -> &Screen {
        self.way.last().unwrap_or(&Screen::Home)
    }

    /// The tab this belongs to.
    pub fn tab(&self) -> &Screen {
        self.way.first().unwrap_or(&Screen::Home)
    }

    pub fn shows(&self) -> Option<&Shows> {
        self.kept.get(self.screen()).map(|k| &k.shows)
    }

    pub fn comic(&self) -> Option<&Comic> {
        match self.shows()? {
            Shows::Comic(comic) => Some(comic),
            _ => None,
        }
    }

    pub fn problem(&self) -> Option<&Problem> {
        self.problem.as_ref()
    }

    /// The list on the screen is an older one, because the site did not answer.
    pub fn is_behind(&self) -> bool {
        self.behind
    }

    pub fn is_loading(&self) -> bool {
        self.asked.is_some()
    }

    /// `None` until a page said so.
    pub fn signed_in(&self) -> Option<bool> {
        self.signed_in
    }

    pub fn can_go_back(&self) -> bool {
        self.way.len() > 1
    }

    /// A tab, or something found in one.
    pub fn go(&mut self, screen: Screen, now: i64) -> Option<Order> {
        if screen.is_tab() {
            self.way.clear();
        } else if matches!(screen, Screen::Search(_)) {
            self.way.retain(|s| !matches!(s, Screen::Search(_)));
        }
        if self.way.last() != Some(&screen) {
            self.way.push(screen);
        }
        self.enter(now)
    }

    pub fn back(&mut self, now: i64) -> Option<Order> {
        if self.way.len() > 1 {
            self.way.pop();
        }
        self.enter(now)
    }

    /// The screen comes into view, for the first time or again.
    pub fn enter(&mut self, now: i64) -> Option<Order> {
        self.problem = None;
        self.then = None;
        let screen = self.screen().clone();
        self.behind = false;
        if !self.kept.contains_key(&screen)
            && let Some((shows, url)) = self.lists.load(&screen, now)
        {
            // From another day: shown, and asked for again.
            self.keep(&screen, shows, url, 0);
        }
        let ages = !matches!(screen, Screen::Comic(_) | Screen::Shelf);
        let kept = self.kept.get(&screen);
        if kept.is_some_and(|k| ages && k.at > 0 && now - k.at < FRESH) {
            self.asked = None;
            return None;
        }
        Some(self.load(now))
    }

    /// Asks the site again.
    pub fn again(&mut self, now: i64) -> Order {
        self.problem = None;
        self.behind = false;
        self.load(now)
    }

    fn load(&mut self, now: i64) -> Order {
        let screen = self.screen().clone();
        // The filters that were chosen are in its address.
        let url = match (&screen, self.kept.get(&screen)) {
            (Screen::Categories, Some(kept)) => kept.url.clone(),
            _ => screen.url(),
        };
        self.asked = Some((screen, now));
        self.at = None;
        self.more_at = 0;
        Order::Load(url)
    }

    /// Presses something on the page of this screen, which may have to be
    /// loaded first; nothing is told when that is under way.
    pub fn press(&mut self, what: Do, now: i64) -> Option<Order> {
        let screen = self.screen().clone();
        let ready = self.at.as_ref() == Some(&screen);
        let meant = Meant::of(&what, self.shows());
        if !ready && self.asked.as_ref().is_some_and(|a| a.0 == screen) {
            self.then = Some((screen, what, meant));
            return None;
        }
        if matches!(what, Do::Filter(..) | Do::Day(_)) {
            self.asked = Some((screen.clone(), now));
            self.more_at = 0;
        }
        if ready {
            return Some(Order::Run(what.script()));
        }
        self.then = Some((screen, what, meant));
        self.problem = None;
        self.behind = false;
        Some(self.load(now))
    }

    /// The end of the list is near.
    pub fn more(&mut self, now: i64) -> Option<Order> {
        let Some(Shows::List(list)) = self.shows() else {
            return None;
        };
        let count = list.cards.len();
        let grows = matches!(self.screen(), Screen::Categories | Screen::Shelf);
        if !grows || count == 0 || count == self.more_at || self.asked.is_some() {
            return None;
        }
        self.more_at = count;
        if self.at.as_ref() != Some(self.screen()) {
            return None;
        }
        let _ = now;
        Some(Order::Run(Do::More.script()))
    }

    /// A page arrived. What was waiting for it is told now.
    pub fn said(&mut self, page: Page, now: i64) -> Option<Order> {
        if page.signed_in.is_some() {
            self.signed_in = page.signed_in;
        }
        if page.signed_in == Some(false) {
            self.forget(&Screen::Shelf);
        }
        let screen = [self.asked.as_ref().map(|a| &a.0), Some(self.screen())]
            .into_iter()
            .flatten()
            .find(|s| s.is(&page.url))?
            .clone();
        self.at = Some(screen.clone());
        if self.asked.as_ref().is_some_and(|a| a.0 == screen) {
            self.asked = None;
        }
        let here = *self.screen() == screen;
        let problem = match &page.shows {
            Shows::Notice(gate) => Some(Problem::Said(gate.clone())),
            Shows::Nothing => Some(Problem::Changed),
            _ => None,
        };
        if here {
            self.problem = problem.clone();
            self.behind = false;
        }
        if problem.is_some() {
            self.then = None;
            return None;
        }
        let mut run = None;
        if let Some((_, what, meant)) = self.then.take_if(|t| t.0 == screen) {
            match still(&what, meant.as_ref(), &page.shows, self.signed_in) {
                Still::There(what) => run = Some(Order::Run(what.script())),
                Still::NotYet => self.then = Some((screen.clone(), what, meant)),
                Still::Done => {}
            }
        }
        let known = self.kept.get(&screen).map(|k| &k.shows);
        if known != Some(&page.shows) {
            self.lists.save(&screen, &page.shows, &page.url, now);
        }
        self.keep(&screen, page.shows, page.url, now);
        run
    }

    fn keep(&mut self, screen: &Screen, shows: Shows, url: String, at: i64) {
        if self.kept.len() >= KEPT {
            let way = &self.way;
            let old = self.kept.iter().filter(|k| !way.contains(k.0));
            let oldest = old.min_by_key(|k| k.1.at).map(|k| k.0.clone());
            if let Some(oldest) = oldest {
                self.kept.remove(&oldest);
            }
        }
        self.kept.insert(screen.clone(), Kept { shows, url, at });
    }

    fn forget(&mut self, screen: &Screen) {
        self.kept.remove(screen);
        self.lists.remove(screen);
    }

    /// The user wants no trace of a comic on this device.
    pub fn forget_comic(&mut self, id: &str) {
        self.lists.remove(&Screen::Comic(id.to_owned()));
    }

    /// Where the page out of sight was sent instead.
    pub fn arrived(&mut self, url: &str) {
        let host = crate::web::host(url).unwrap_or_default();
        if host == "passport.bilibili.com" && self.asked.take().is_some() {
            self.signed_in = Some(false);
            self.forget(&Screen::Shelf);
            self.at = None;
            self.problem = Some(Problem::SignIn);
        }
    }

    /// The browser could not load it. An older list is better than none,
    /// unless something on it was pressed.
    pub fn failed(&mut self, why: String) {
        if self.asked.take().is_some() {
            self.at = None;
            self.behind = self.then.take().is_none() && self.shows().is_some();
            self.problem = (!self.behind).then_some(Problem::NoAnswer(why));
        }
    }

    /// To be asked now and then while something loads.
    pub fn check(&mut self, now: i64) {
        if self.asked.as_ref().is_some_and(|a| now - a.1 > PATIENCE) {
            self.failed("Bilibili did not answer in time.".into());
        }
    }

    /// The user signed in or out: what is known is another's.
    pub fn account_changed(&mut self, now: i64) -> Order {
        self.kept.retain(|s, _| matches!(s, Screen::Ranking(_)));
        self.lists.remove_personal();
        self.signed_in = None;
        self.again(now)
    }

    /// The page out of sight is gone.
    pub fn closed(&mut self) {
        self.at = None;
        self.asked = None;
        self.then = None;
    }

    /// The chapters of the comic on the screen, and which of them to go on
    /// with. `known` is what the store has.
    pub fn chapters(&self, known: &[SiteChapter], now: i64) -> (Vec<Row>, usize) {
        let Some(comic) = self.comic() else {
            return (Vec::new(), 0);
        };
        let rows = rows(comic, known, self.seen.get(&comic.card.id).copied(), now);
        let mut opened = known.iter().filter(|k| !k.is_only_marked());
        let read = opened.find(|k| k.page > 0 || k.finished);
        let on = super::go_on(&rows, read);
        (rows, on)
    }

    /// The comic on the screen, to be given to [`visit`].
    pub fn visited(&self) -> Option<SiteComic> {
        let comic = self.comic()?;
        let card = comic.card.clone();
        Some(SiteComic {
            site: SITE.into(),
            id: card.id,
            title: card.title,
            cover: card.cover,
            chapters: comic.chapters.len() as u32,
            opened: 0,
        })
    }

    /// How many chapters the comic had before this visit.
    pub fn saw(&mut self, comic: &str, chapters: u32) {
        let seen = self.seen.entry(comic.to_owned());
        seen.or_insert(chapters as usize);
    }
}

/// What was pressed, by its name: the new page may have it elsewhere.
enum Meant {
    Chapter(super::Chapter),
    Day(String),
}

impl Meant {
    fn of(what: &Do, shown: Option<&Shows>) -> Option<Self> {
        match (what, shown?) {
            (Do::Chapter(n), Shows::Comic(c)) => c.chapters.get(*n).cloned().map(Meant::Chapter),
            (Do::Day(n), Shows::List(l)) => {
                let day = l.choices.first()?.options.get(*n)?;
                Some(Meant::Day(day.0.clone()))
            }
            _ => None,
        }
    }
}

enum Still {
    There(Box<Do>),
    NotYet,
    /// Nothing is left to do.
    Done,
}

/// What to press on a page that has arrived.
fn still(what: &Do, meant: Option<&Meant>, page: &Shows, signed_in: Option<bool>) -> Still {
    let at = match (meant, page) {
        (Some(Meant::Chapter(meant)), Shows::Comic(comic)) => {
            let is = |c: &super::Chapter| c.number == meant.number;
            let exactly = |c: &super::Chapter| is(c) && c.name == meant.name;
            let all = &comic.chapters;
            let at = all.iter().position(exactly);
            at.or_else(|| all.iter().position(is)).map(Do::Chapter)
        }
        (Some(Meant::Day(meant)), Shows::List(list)) => {
            let days = list.choices.first().map(|c| &c.options[..]);
            let at = days.unwrap_or_default().iter().position(|d| d.0 == *meant);
            at.map(Do::Day)
        }
        _ => {
            if let (Do::Follow(yes), Shows::Comic(comic)) = (what, page)
                && (comic.followed == *yes || signed_in == Some(false))
            {
                return Still::Done;
            }
            Some(what.clone())
        }
    };
    at.map_or(Still::NotYet, |what| Still::There(Box::new(what)))
}

/// Remembers a comic. Returns how many chapters it had at the last visit, 0
/// at the first one.
pub fn visit(store: &Store, comic: &SiteComic) -> Result<u32, String> {
    let before = store.site_comic(&comic.site, &comic.id)?;
    store.see_site_comic(comic)?;
    Ok(before.map_or(0, |c| c.chapters))
}

/// A comic to go on with.
#[derive(Clone, Debug, PartialEq)]
pub struct Going {
    pub comic: SiteComic,
    pub chapter: SiteChapter,
}

impl Going {
    /// `Ch. 12 · 60%`
    pub fn note(&self) -> String {
        let chapter = super::chapter_label(&self.chapter.number);
        if self.chapter.finished {
            return format!("{chapter} · finished");
        }
        match self.chapter.pages {
            0 => chapter,
            pages => {
                let part = self.chapter.page as f32 / pages as f32;
                format!("{chapter} · {:.0}%", part.min(1.0) * 100.0)
            }
        }
    }
}

pub fn going(store: &Store, most: u32) -> Result<Vec<Going>, String> {
    let mut going = Vec::new();
    for comic in store.site_comics(Some(SITE), most)? {
        if comic.opened == 0 {
            break;
        }
        let chapters = store.site_chapters(SITE, &comic.id)?;
        let mut opened = chapters.into_iter().filter(|c| !c.is_only_marked());
        let last = opened.find(|c| c.page > 0 || c.finished);
        if let Some(chapter) = last {
            going.push(Going { comic, chapter });
        }
    }
    Ok(going)
}

// --------------------------------------------------------------- a chapter

/// The open chapter: what its page says, and what is to be done about it.
pub struct Reader {
    pub comic: String,
    pub title: String,
    pub now: Reading,
    pub chapters: Vec<(String, bool)>,
    /// Which of them is open.
    pub open: Option<usize>,
    pub settings: Vec<Setting>,
    /// Higher than wide: one page at a time.
    portrait: bool,
    chapter: String,
    since: i64,
    reloaded: bool,
    go_to: Option<(u32, f32)>,
    /// What stands in the way, and since when.
    gate: Option<(Gate, i64)>,
    /// The user went on after the last page.
    past: bool,
    asked_settings: bool,
    made_single: bool,
    /// What the store has.
    stored: Option<(SiteChapter, i64)>,
    /// Time in this chapter without the pauses, and when it last moved.
    read: i64,
    moved: i64,
    looked_up: u32,
}

/// What to do after [`Reader::said`] or [`Reader::check`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Next {
    pub run: Vec<String>,
    /// The site failed; once is no reason to bother the user.
    pub reload: bool,
}

impl Reader {
    /// `at`: page and part of it to go to.
    pub fn new(comic: &str, title: &str, at: Option<(u32, f32)>, portrait: bool, now: i64) -> Self {
        Self {
            comic: comic.to_owned(),
            title: title.to_owned(),
            now: Reading::default(),
            chapters: Vec::new(),
            open: None,
            settings: Vec::new(),
            portrait,
            chapter: String::new(),
            since: now,
            reloaded: false,
            go_to: at.filter(|a| a.0 > 1 || a.1 > 0.0),
            gate: None,
            past: false,
            asked_settings: false,
            made_single: false,
            stored: None,
            read: 0,
            moved: now,
            looked_up: 0,
        }
    }

    pub fn said(&mut self, said: Reading, now: i64) -> Next {
        let mut next = Next::default();
        let Some(Place::Chapter { comic, chapter }) = place(&said.url) else {
            return next;
        };
        if chapter != self.chapter {
            // The first one is the one that was asked for.
            if !self.chapter.is_empty() {
                self.go_to = None;
                self.stored = None;
                self.reloaded = false;
            }
            self.chapter = chapter;
            self.comic = comic;
            self.since = now;
            self.gate = None;
            self.open = None;
            (self.read, self.moved, self.looked_up) = (0, now, 0);
        }
        self.moves(now);
        if said.page != self.now.page || !said.end {
            self.past = false;
        }
        if !said.comic.is_empty() {
            self.title.clone_from(&said.comic);
        }
        if said.ready {
            self.gate = None;
            if let Some((page, part)) = self.go_to.take_if(|_| said.pages > 0) {
                next.run.push(Do::Go(page.min(said.pages), part).script());
            }
            if !said.strip && !self.asked_settings {
                self.asked_settings = true;
                next.run.push(Do::AskSettings.script());
            }
        } else {
            // On the way to another chapter, before the address says so.
            if self.now.ready {
                self.since = now;
            }
            let gate = said.gate();
            if gate.as_ref() != self.gate.as_ref().map(|g| &g.0) {
                self.gate = gate.map(|g| (g, now));
            }
        }
        self.now = said;
        next
    }

    fn moves(&mut self, now: i64) {
        self.read += (now - self.moved).clamp(0, PAUSE);
        self.moved = now;
    }

    /// Where a word on a card or in the word list is from: `柯南 · chapter 12`.
    pub fn source_name(&self) -> String {
        let place = self.now.place_name();
        if self.title.is_empty() {
            return place;
        }
        format!("{}{}", self.title, place.trim_start_matches("Bilibili"))
    }

    pub fn looked_up(&mut self, now: i64) {
        self.moves(now);
        self.looked_up += 1;
    }

    /// `12 min · 7 words looked up`, for the end card.
    pub fn summary(&self) -> String {
        let minutes = (self.read + 30_000) / 60_000;
        let time = match minutes {
            0 => "Less than a minute".to_owned(),
            n => format!("{n} min"),
        };
        match self.looked_up {
            0 => time,
            1 => format!("{time} · 1 word looked up"),
            n => format!("{time} · {n} words looked up"),
        }
    }

    /// To be asked now and then until [`Reader::is_shown`] or a gate.
    pub fn check(&mut self, now: i64) -> Next {
        let waited = now - self.since > BLANK;
        let failed = !self.now.ready && waited && !self.reloaded;
        let known = |g: &(Gate, i64)| matches!(g.0, Gate::SignIn | Gate::Locked);
        let worth = self.gate.as_ref().is_none_or(|g| g.0.may_pass());
        if failed && worth && !self.gate.as_ref().is_some_and(known) {
            self.reloaded = true;
            self.since = now;
            self.gate = None;
            return Next {
                reload: true,
                ..Next::default()
            };
        }
        let mut next = Next::default();
        // The site's own choices are there a little after the pages.
        if self.now.spread && self.portrait && !self.made_single && !self.settings.is_empty() {
            self.made_single = true;
            let one = Do::Choose("页面模式".into(), "单页".into());
            next.run.push(one.script());
        }
        next
    }

    /// Why the chapter is not there. It is told once that is certain.
    pub fn gate(&self, now: i64) -> Option<Gate> {
        if self.now.ready {
            return None;
        }
        let waited = now - self.since > BLANK;
        match &self.gate {
            Some((gate @ (Gate::SignIn | Gate::Locked), since)) => {
                (now - since > SETTLED).then(|| gate.clone())
            }
            Some((gate, _)) => {
                (waited && (self.reloaded || !gate.may_pass())).then(|| gate.clone())
            }
            None => (waited && self.reloaded).then(|| Gate::Unknown(String::new())),
        }
    }

    /// The first page is drawn.
    pub fn is_shown(&self) -> bool {
        self.now.ready
    }

    /// The browser loads the chapter again.
    pub fn reloading(&mut self, now: i64) {
        if self.now.pages > 0 && self.now.ready {
            self.go_to = Some(self.now.at());
        }
        self.now.ready = false;
        self.since = now;
        self.gate = None;
        self.reloaded = false;
        self.asked_settings = false;
    }

    /// `true` when there is something to do in the page.
    pub fn step(&mut self, by: i32) -> Option<String> {
        if by > 0 && self.at_end() {
            self.past = true;
            return None;
        }
        self.past = false;
        Some(Do::Step(by).script())
    }

    /// Turns the page to a side of the screen.
    pub fn side(&mut self, right: bool) -> Option<String> {
        self.step(if right != self.is_right_to_left() {
            1
        } else {
            -1
        })
    }

    pub fn is_right_to_left(&self) -> bool {
        !self.now.strip
            && self.settings.iter().any(|s| {
                s.name == "翻页方向" && s.chosen == s.options.iter().position(|o| o.0 == "日漫模式")
            })
    }

    pub fn at_end(&self) -> bool {
        self.now.end || !self.now.strip && self.now.pages > 0 && self.now.page >= self.now.pages
    }

    /// 夜读's card at the end: under a strip, and after the last page.
    pub fn shows_end(&self) -> bool {
        self.now.ready && self.now.end || self.past
    }

    pub fn heard(&mut self, list: Vec<(String, bool)>, open: Option<usize>) {
        self.chapters = list;
        self.open = open;
    }

    /// What the store is to know, when that has changed enough.
    pub fn progress(&mut self, now: i64) -> Option<SiteChapter> {
        if !self.now.ready || self.go_to.is_some() || self.now.pages == 0 {
            return self.blocked(now);
        }
        let (number, name) = self.now.number();
        let (page, part) = self.now.at();
        let ended = self.at_end();
        let place = SiteChapter {
            site: SITE.into(),
            comic: self.comic.clone(),
            id: self.chapter.clone(),
            number,
            name,
            page,
            part,
            pages: self.now.pages,
            finished: ended,
            blocked: None,
            opened: now,
            changed: 0,
        };
        let same = self.stored.as_ref().is_some_and(|(was, at)| {
            let there = was.page == page && was.finished == ended && was.id == place.id;
            there && (was.part == part || now - at < 3000)
        });
        if same {
            return None;
        }
        self.stored = Some((place.clone(), now));
        Some(place)
    }

    /// The same when the chapter is left.
    pub fn last_place(&mut self, now: i64) -> Option<SiteChapter> {
        if let Some(stored) = &mut self.stored {
            stored.1 = 0;
        }
        self.progress(now)
    }

    fn blocked(&mut self, now: i64) -> Option<SiteChapter> {
        let kept = |s: &(SiteChapter, i64)| s.0.id == self.chapter && s.0.blocked.is_some();
        if self.stored.as_ref().is_some_and(kept) || !matches!(self.gate(now)?, Gate::Region(_)) {
            return None;
        }
        let (number, name) = self.now.number();
        let place = SiteChapter {
            site: SITE.into(),
            comic: self.comic.clone(),
            id: self.chapter.clone(),
            number,
            name,
            blocked: Some(now),
            opened: now,
            ..SiteChapter::default()
        };
        self.stored = Some((place.clone(), now));
        Some(place)
    }

    pub fn url(&self) -> String {
        super::chapter_url(&self.comic, &self.chapter)
    }
}

/// What a row of the chapter list shows at its end.
impl Row {
    pub fn is_done(&self) -> bool {
        self.read == Read::Done
    }
}
