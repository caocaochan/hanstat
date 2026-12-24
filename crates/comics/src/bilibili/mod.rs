//! Bilibili Manga (docs/comics-plan.md §8): what its pages show, for 夜读's
//! own screens. Everything that knows the site's markup is in this folder.
//!
//! A page out of sight loads what the user asked for and hands its text over
//! ([`page`]). Nothing here asks the site for anything, and nothing decodes
//! what it encodes.

mod browse;
mod lists;
pub mod words;

use crate::store::{SiteChapter, Store};
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use browse::{Browse, Going, Next, Order, Problem, Reader, Screen, going, visit};

pub const HOME: &str = "https://manga.bilibili.com/";
/// Comics the user follows, once signed in.
pub const SHELF: &str = "https://manga.bilibili.com/account-center/my-favourite";
pub const SIGN_IN: &str =
    "https://passport.bilibili.com/login?gourl=https%3A%2F%2Fmanga.bilibili.com%2F";
/// What this site is called in the store.
pub const SITE: &str = "bilibili";
const HOST: &str = "manga.bilibili.com";
const LONGEST_MESSAGE: usize = 12 << 20;
const CARDS: usize = 2000;

// --------------------------------------------------------------- addresses

/// The comic and chapter an address of the site leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Comic(String),
    Chapter { comic: String, chapter: String },
    Other,
}

/// `None` when it is another site's.
pub fn place(url: &str) -> Option<Place> {
    if crate::web::host(url)? != HOST {
        return None;
    }
    let path = url.split(['?', '#']).next()?.split('/').skip(3);
    let path: Vec<&str> = path.filter(|p| !p.is_empty() && *p != "m").collect();
    let digits = |s: &str| !s.is_empty() && s.len() < 12 && s.bytes().all(|b| b.is_ascii_digit());
    let comic = |s: &str| {
        s.strip_prefix("mc")
            .filter(|n| digits(n))
            .map(str::to_owned)
    };
    Some(match path[..] {
        ["detail", id] => comic(id).map_or(Place::Other, Place::Comic),
        [id, chapter] if digits(chapter) => {
            comic(id).map_or(Place::Other, |comic| Place::Chapter {
                comic,
                chapter: chapter.to_owned(),
            })
        }
        _ => Place::Other,
    })
}

pub fn comic_url(comic: &str) -> String {
    format!("{HOME}detail/mc{comic}")
}

pub fn chapter_url(comic: &str, chapter: &str) -> String {
    format!("{HOME}mc{comic}/{chapter}")
}

pub fn ranking_url(list: &str) -> String {
    format!("{HOME}ranking/{list}")
}

pub fn updates_url() -> String {
    format!("{HOME}updates")
}

pub fn categories_url() -> String {
    format!("{HOME}classify")
}

pub fn search_url(words: &str) -> String {
    let mut url = format!("{HOME}search?keyword=");
    crate::web::encode(words.trim(), &mut url);
    url
}

/// Whether the user is back from signing in.
pub fn is_signed_in_at(url: &str) -> bool {
    crate::web::host(url) == Some(HOST)
}

/// A cover this many pixels wide, from the site's own picture server.
pub fn picture_url(url: &str, width: u32) -> Option<String> {
    let plain = url.split('@').next()?;
    let host = crate::web::host(plain)?;
    let known = host == "hdslb.com" || host.ends_with(".hdslb.com");
    // Few widths, so that the same picture is not fetched for each window.
    let width = [160, 240, 320, 480, 640, 960, 1280, 1920]
        .into_iter()
        .find(|w| *w >= width)
        .unwrap_or(1920);
    let secure = plain.split_once("://")?.1;
    known.then(|| format!("https://{secure}@{width}w.webp"))
}

// ----------------------------------------------------------------- scripts

/// The colours the site's own pages get.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Theme {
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

impl Theme {
    fn css(&self) -> String {
        let colour = |c: &str| -> String {
            let plain = c.len() <= 9 && c.starts_with('#');
            let good = plain && c[1..].bytes().all(|b| b.is_ascii_hexdigit());
            if good {
                c.to_owned()
            } else {
                "#808080".to_owned()
            }
        };
        let roles = [
            ("bg-page", &self.desk),
            ("bg-surface", &self.page),
            ("bg-muted", &self.bar),
            ("bg-sidebar", &self.bar),
            ("bg-elevated", &self.surface),
            ("bg-hover", &self.surface),
            ("text-primary", &self.text),
            ("text-secondary", &self.subtle),
            ("text-tertiary", &self.muted),
            ("border", &self.border),
            ("border-primary", &self.border),
            ("border-secondary", &self.border),
            ("border-strong", &self.border),
            ("action", &self.accent),
            ("on-action", &self.on_accent),
        ];
        let mut css = String::from(":root,.theme-dark,.theme-light{");
        for (name, value) in roles {
            css.push_str(&format!("--manga-{name}:{}!important;", colour(value)));
        }
        css.push('}');
        let places = [
            ("@desk@", &self.desk),
            ("@page@", &self.page),
            ("@surface@", &self.surface),
            ("@text@", &self.text),
            ("@muted@", &self.muted),
            ("@border@", &self.border),
            ("@accent@", &self.accent),
            ("@on@", &self.on_accent),
        ];
        let mut rest = include_str!("theme.css").to_owned();
        for (place, value) in places {
            rest = rest.replace(place, &colour(value));
        }
        css.push_str(&rest);
        css
    }
}

fn js(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into())
}

/// What the script does in a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// It is never on the screen, and hands over what it shows.
    Hidden,
    /// A chapter or the sign-in form, with bars of 夜读.
    Shown,
    /// The site's own page, in the colours of 夜读.
    Site,
}

/// Runs in every page before the page's own scripts, and does nothing on
/// other sites.
pub fn script(role: Role, theme: Option<&Theme>) -> String {
    let role = match role {
        Role::Hidden => "hidden",
        Role::Shown => "shown",
        Role::Site => "site",
    };
    let script = include_str!("site.js").replace("@ROLE@", role);
    match theme {
        None => script,
        Some(theme) => script
            .replace("@DARK@", if theme.dark { "1" } else { "0" })
            .replace("'@THEME@'", &js(&theme.css())),
    }
}

/// What the page's script is told to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    // In the page out of sight
    /// Press a chapter, counted from 0 in the page's order: the address it
    /// opens comes back as [`Said::Open`].
    Chapter(usize),
    /// Choose in the nth group of filters, or an order of the shelf, or the nth
    /// day of the updates.
    Filter(usize, usize),
    Day(usize),
    More,
    Follow(bool),
    // In a chapter
    Go(u32, f32),
    Step(i32),
    NextChapter(bool),
    OpenChapter(usize),
    AskChapters,
    AskSettings,
    Choose(String, String),
    Theme(Theme),
    /// Everything `scale` times as large, moved by `x` and `y`. Any turn goes
    /// back to whole pages.
    Zoom {
        x: f32,
        y: f32,
        scale: f32,
    },
    Again,
}

impl Do {
    pub fn script(&self) -> String {
        let call = match self {
            Do::Chapter(n) => format!("press('.episode-list .list-data .list-item',{n})"),
            Do::Filter(group, n) => format!(
                "press('.style-section .tag-block:nth-of-type({}) .style-tag,.pivot-button',{n})",
                group + 1
            ),
            Do::Day(n) => format!("press('[class*=\"_dateSelector\"] button',{n})"),
            Do::More => "more()".into(),
            Do::Follow(true) => "press('.do-favourite')".into(),
            Do::Follow(false) => {
                "press('.manga-info .dialog-layout .confirm',0,'.do-favourite')".into()
            }
            Do::Go(page, part) => format!("go({page},{})", part.clamp(0.0, 1.0)),
            Do::Step(by) => format!("step({by})"),
            Do::NextChapter(next) => format!("chapter({next})"),
            Do::OpenChapter(n) => format!("openChapter({n})"),
            Do::AskChapters => "chapters()".into(),
            Do::AskSettings => "settings()".into(),
            Do::Choose(name, option) => format!("choose({},{})", js(name), js(option)),
            Do::Theme(theme) => format!("theme({},{})", js(&theme.css()), theme.dark),
            Do::Zoom { x, y, scale } => format!("zoom({x},{y},{scale})"),
            Do::Again => "again()".into(),
        };
        format!("window.__yeduSite&&__yeduSite.{call}")
    }
}

// ---------------------------------------------------------------- messages

#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Page(Box<Page>),
    /// The address of the chapter that was pressed.
    Open(String),
    Read(Box<Reading>),
    /// Labels and locks of all chapters, and which is open.
    Chapters(Vec<(String, bool)>, Option<usize>),
    Settings(Vec<Setting>),
    /// On the pictures, with a mouse.
    Click(f32, f32),
}

/// What a chapter's page shows now.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Reading {
    pub url: String,
    pub comic: String,
    pub chapter: String,
    /// From 1; 0 before it is known.
    pub page: u32,
    pub pages: u32,
    /// In a strip: the page at the top, from 0, and how much of it is above.
    pub place: Option<(u32, f32)>,
    /// The last page was passed.
    pub end: bool,
    pub strip: bool,
    pub ready: bool,
    pub spread: bool,
    pub prev: bool,
    pub next: bool,
    gate: Option<String>,
    text: String,
}

/// Why a chapter is not shown (§8.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gate {
    SignIn,
    /// The site's own choices are on the page.
    Locked,
    Region(String),
    Removed(String),
    /// The site says something else, or nothing.
    Unknown(String),
}

impl Gate {
    fn from_words(site: &str) -> Self {
        let text = site.trim().to_owned();
        let says = |words: &[&str]| words.iter().any(|w| text.contains(w));
        if says(&["地区", "地區", "区域", "區域"]) {
            Gate::Region(text)
        } else if says(&["下架", "已下线", "不存在", "已删除", "找不到"]) {
            Gate::Removed(text)
        } else {
            Gate::Unknown(text)
        }
    }

    /// The site failed, and may not when asked again.
    pub fn may_pass(&self) -> bool {
        matches!(self, Gate::Unknown(t) if t.is_empty() || t.contains("失败") || t.contains("刷新") || t.contains("decrypt"))
    }
}

impl Reading {
    /// [`Gate::Unknown`] and those found by their words are also there while
    /// a chapter still loads: only to be believed after a while.
    pub fn gate(&self) -> Option<Gate> {
        if self.ready {
            return None;
        }
        Some(match self.gate.as_deref()? {
            "sign_in" => Gate::SignIn,
            "locked" => Gate::Locked,
            _ => Gate::from_words(&self.text),
        })
    }

    /// `第 002 话 温泉` → number and name.
    pub fn number(&self) -> (String, String) {
        split_label(&self.chapter)
    }

    /// Where to go on, as [`Do::Go`] takes it.
    pub fn at(&self) -> (u32, f32) {
        match self.place {
            Some((page, part)) if self.strip => (page + 1, part),
            _ => (self.page.max(1), 0.0),
        }
    }
}

/// A choice in the site's reader, in its own words and in 夜读's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    pub name: String,
    pub label: String,
    pub options: Vec<(String, String)>,
    pub chosen: Option<usize>,
    /// The comic allows only the chosen one.
    pub fixed: bool,
}

fn english(site: &str) -> String {
    match site {
        "阅读模式" => "Reading",
        "左右翻页" => "Pages",
        "上下滚动" => "Strip",
        "页面模式" => "At once",
        "双页" => "Two pages",
        "单页" => "One page",
        "翻页方向" => "Direction",
        "普通模式" => "Left to right",
        "日漫模式" => "Right to left",
        other => other,
    }
    .to_owned()
}

#[derive(Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
enum Raw {
    Page {
        url: String,
        #[serde(default)]
        user: Option<bool>,
        #[serde(default)]
        json: String,
        #[serde(default)]
        html: String,
    },
    Open {
        url: String,
    },
    Read(Reading),
    Chapters {
        at: i64,
        list: Vec<(String, bool)>,
    },
    Settings {
        list: Vec<RawSetting>,
    },
    Click {
        x: f32,
        y: f32,
    },
}

#[derive(Deserialize)]
struct RawSetting {
    name: String,
    options: Vec<String>,
    chosen: i64,
    fixed: bool,
}

/// Reads a message of [`script`]. The page can send anything: `None` is not
/// one of ours.
pub fn message(json: &str) -> Option<Said> {
    if json.len() > LONGEST_MESSAGE {
        return None;
    }
    Some(match serde_json::from_str(json).ok()? {
        Raw::Page {
            url,
            user,
            json,
            html,
        } => Said::Page(Box::new(page(&url, user, &json, &html)?)),
        Raw::Open { url } => {
            matches!(place(&url)?, Place::Chapter { .. }).then_some(Said::Open(url))?
        }
        Raw::Read(r) => {
            matches!(place(&r.url)?, Place::Chapter { .. }).then_some(Said::Read(Box::new(r)))?
        }
        Raw::Chapters { at, list } => {
            let at = usize::try_from(at).ok().filter(|n| *n < list.len());
            Said::Chapters(list, at)
        }
        Raw::Click { x, y } => Said::Click(x, y),
        Raw::Settings { list } => Said::Settings(
            list.into_iter()
                .take(12)
                .map(|s| Setting {
                    label: english(&s.name),
                    options: s
                        .options
                        .into_iter()
                        .map(|o| (english(&o), o))
                        .map(|(label, o)| (o, label))
                        .collect(),
                    chosen: usize::try_from(s.chosen).ok(),
                    fixed: s.fixed,
                    name: s.name,
                })
                .collect(),
        ),
    })
}

// ------------------------------------------------------------------- pages

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub title: String,
    pub cover: String,
    /// `Ch. 1172` or `Completed · 208 chapters`.
    pub note: String,
    pub author: String,
    pub tags: Vec<String>,
    pub summary: String,
    /// A picture wider than it is high.
    pub wide: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub cards: Vec<Card>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub name: String,
    /// The site's words and 夜读's.
    pub options: Vec<(String, String)>,
    pub chosen: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct List {
    /// Lists of the ranking or days of the updates, or the filters.
    pub choices: Vec<Choice>,
    pub cards: Vec<Card>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Comic {
    pub card: Card,
    /// `Every Monday`, in the site's words.
    pub schedule: String,
    pub followed: bool,
    pub chapters: Vec<Chapter>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chapter {
    pub number: String,
    pub name: String,
    pub locked: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shows {
    Home {
        featured: Vec<Card>,
        /// The ranking: Japan, China, Korea.
        popular: Vec<Group>,
        more: Vec<Group>,
    },
    List(List),
    Comic(Comic),
    /// The site says why it shows nothing.
    #[serde(skip)]
    Notice(Gate),
    /// The page is there, but not what 夜读 knows to look for.
    #[serde(skip)]
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub url: String,
    /// `None`: the page does not say.
    pub signed_in: Option<bool>,
    pub shows: Shows,
}

fn page(url: &str, signed_in: Option<bool>, json: &str, html: &str) -> Option<Page> {
    let place = place(url)?;
    let path = url.split(['?', '#']).next()?;
    let path = path.trim_end_matches('/').split('/').nth(3).unwrap_or("");
    let shows = match (place, path) {
        (Place::Comic(id), _) => comic(&id, html).map(Shows::Comic).or_else(|| notice(html)),
        (_, "") => home(json),
        (_, "ranking") => ranking(json).map(Shows::List),
        (_, "updates" | "classify" | "search" | "account-center") => {
            list(html, path).map(Shows::List)
        }
        _ => None,
    };
    Some(Page {
        url: url.to_owned(),
        signed_in,
        shows: shows.unwrap_or(Shows::Nothing),
    })
}

fn secure(url: &str) -> String {
    let rest = url.split_once("//").map_or(url, |u| u.1);
    let rest = rest.split('@').next().unwrap_or(rest);
    format!("https://{rest}")
}

fn completed(chapters: u64) -> String {
    match chapters {
        0 => "Completed".into(),
        1 => "Completed · 1 chapter".into(),
        n => format!("Completed · {n} chapters"),
    }
}

/// The site's line under a title, in 夜读's words.
fn note(site: &str) -> String {
    let site = site.trim();
    let number = |after: &str| -> Option<String> {
        let rest = site.split_once(after)?.1;
        let rest = rest.split(" / ").next()?.trim();
        let rest = rest.trim_end_matches(['话', '話', '回']).trim();
        (!rest.is_empty()).then(|| rest.to_owned())
    };
    // The shelf: how far the user is on Bilibili.
    let read = number("看到").map(|n| chapter_label(&n));
    if read.is_some() || site.starts_with("未看") {
        let last = number("更新至").map(|n| chapter_label(&n));
        let count = number("共");
        return match (read, last, count) {
            (Some(read), Some(last), _) => match last.strip_prefix("Ch. ") {
                Some(last) if read.starts_with("Ch. ") => format!("{read} of {last}"),
                _ => format!("{read} · latest {last}"),
            },
            (Some(read), None, Some(count)) => format!("{read} of {count}"),
            (Some(read), None, None) => read,
            (None, Some(last), _) => format!("Not started · {last}"),
            (None, None, Some(count)) => format!("Not started · {count} chapters"),
            (None, None, None) => "Not started".into(),
        };
    }
    if site.contains("完结") || site.contains("完結") {
        let count = number("共").and_then(|n| n.parse().ok());
        return completed(count.unwrap_or(0));
    }
    if let Some(n) = number("更新至") {
        return chapter_label(&n);
    }
    match site {
        "连载中" => "Ongoing".into(),
        _ => site.to_owned(),
    }
}

/// `002` and `第2话` → `Ch. 2`; `番外` stays.
pub fn chapter_label(number: &str) -> String {
    let number = number.trim();
    let bare = number.strip_prefix('第').map(str::trim_start);
    let number = bare
        .map(|n| n.trim_end_matches(['话', '話', '回']).trim_end())
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or(number);
    let plain = number.trim_start_matches('0');
    if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
        format!("Ch. {}", if plain.is_empty() { "0" } else { plain })
    } else {
        number.to_owned()
    }
}

fn split_label(label: &str) -> (String, String) {
    let label = label.trim();
    if let Some((number, name)) = label
        .strip_prefix('第')
        .and_then(|l| l.split_once(['话', '話']))
    {
        return (number.trim().to_owned(), name.trim().to_owned());
    }
    match label.split_once(' ') {
        Some((number, name)) => (number.trim().to_owned(), name.trim().to_owned()),
        None => (label.to_owned(), String::new()),
    }
}

impl Card {
    fn from_json(v: &Value) -> Option<Self> {
        let text = |key: &str| v[key].as_str().unwrap_or_default().trim().to_owned();
        let id = v["comic_id"].as_u64().or(v["id"].as_u64())?;
        let names = |key: &str| -> Vec<String> {
            let list = v[key].as_array().into_iter().flatten();
            list.filter_map(|t| t.as_str().or(t["name"].as_str()))
                .map(str::to_owned)
                .collect()
        };
        let last = text("last_short_title");
        let summary = [text("evaluate"), text("comic_introduction")];
        let mut tags = names("styles");
        tags.extend(names("tags"));
        tags.truncate(4);
        let wide = text("horizontal_cover");
        Some(Self {
            id: id.to_string(),
            title: Some(text("title")).filter(|t| !t.is_empty())?,
            cover: secure(&text("vertical_cover")),
            note: if v["is_finish"] == 1 {
                completed(v["total"].as_u64().unwrap_or(0))
            } else if last.is_empty() {
                String::new()
            } else {
                chapter_label(&last)
            },
            author: names("author").join("，"),
            tags,
            summary: summary
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or_default(),
            wide: (!wide.is_empty()).then(|| secure(&wide)),
        })
    }
}

fn cards(v: &Value) -> Vec<Card> {
    let list = v.as_array().into_iter().flatten();
    list.filter_map(Card::from_json).take(CARDS).collect()
}

fn home(json: &str) -> Option<Shows> {
    let page: Value = serde_json::from_str(json).ok()?;
    let data = &page["data"];
    let group = |name: &str, cards: Vec<Card>| Group {
        name: name.to_owned(),
        cards,
    };
    let two = |key: &str| {
        let mut both = cards(&data[key]["firstGroup"]);
        both.extend(cards(&data[key]["secondGroup"]));
        both
    };
    let popular = [("Japan", "JP"), ("China", "CN"), ("Korea", "KO")]
        .map(|(name, key)| group(name, cards(&data["ranking"][key])));
    let popular: Vec<Group> = popular
        .into_iter()
        .filter(|g| !g.cards.is_empty())
        .collect();
    let more = [
        group("New", cards(&data["latestWorks"]["list"])),
        group("Originals", cards(&data["originalWorks"]["list"])),
        group("Best sellers", two("hotSeller")),
        group("Talked about", two("internetHot")),
        group("Completed", two("completedComic")),
    ];
    (!popular.is_empty()).then(|| Shows::Home {
        featured: cards(&data["recommendation"]["comics"])
            .into_iter()
            .filter(|c| c.wide.is_some())
            .collect(),
        popular,
        more: more.into_iter().filter(|g| !g.cards.is_empty()).collect(),
    })
}

fn ranking(json: &str) -> Option<List> {
    let page: Value = serde_json::from_str(json).ok()?;
    let data = &page["data"];
    let now = data["currentRankId"].as_i64();
    let lists = data["rankInfo"]["list"].as_array()?;
    // Chosen by number: the site's words here are the number.
    let options: Vec<(String, String)> = lists
        .iter()
        .filter_map(|l| {
            let name = l["name"].as_str()?;
            let label = match name {
                "新作榜" => "New",
                "男生榜" => "For him",
                "女生榜" => "For her",
                "国漫榜" => "China",
                "日漫榜" => "Japan",
                "韩漫榜" => "Korea",
                "宝藏榜" => "Hidden gems",
                "完结榜" => "Completed",
                "原创榜" => "Originals",
                other => other,
            };
            Some((l["id"].as_i64()?.to_string(), label.to_owned()))
        })
        .collect();
    let chosen = options
        .iter()
        .position(|o| Some(&o.0) == now.map(|n| n.to_string()).as_ref());
    let cards = cards(&data["rankListInfo"]);
    (!cards.is_empty()).then(|| List {
        choices: vec![Choice {
            name: String::new(),
            options,
            chosen: chosen.unwrap_or(0),
        }],
        cards,
    })
}

fn css(selector: &str) -> Selector {
    Selector::parse(selector).expect("a selector of ours")
}

fn text(el: ElementRef) -> String {
    let all: String = el.text().collect();
    all.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn first<'a>(el: ElementRef<'a>, selector: &str) -> Option<ElementRef<'a>> {
    el.select(&css(selector)).next()
}

/// The picture an element shows, as `img` or in its style.
fn picture(el: ElementRef) -> Option<String> {
    let own = |e: ElementRef| -> Option<String> {
        if let Some(src) = e.attr("src") {
            return Some(src.to_owned());
        }
        let style = e.attr("style")?.split_once("url(")?.1;
        let url = style.split(')').next()?.trim_matches(['"', '\'', ' ']);
        Some(url.to_owned())
    };
    let shown = css("img[src],[style*=\"url(\"]");
    el.select(&shown)
        .filter_map(own)
        .chain(own(el))
        .find(|u| u.contains("hdslb.com/"))
        .map(|u| secure(&u))
}

fn comic_in(link: ElementRef) -> Option<String> {
    let href = link.attr("href")?;
    match place(&format!("{HOME}{}", href.trim_start_matches('/')))? {
        Place::Comic(id) => Some(id),
        _ => None,
    }
}

/// Every comic a page links to. It goes by what a card must have, a link, a
/// title and a picture, and not by the names of its parts, which change.
fn cards_in(root: ElementRef) -> Vec<Card> {
    let links = css("a[href*=\"/detail/mc\"]");
    let mut found: Vec<Card> = Vec::new();
    for link in root.select(&links) {
        let Some(id) = comic_in(link) else { continue };
        if found.len() >= CARDS || found.last().is_some_and(|c| c.id == id) {
            continue;
        }
        // The largest part around the link that is about this comic only.
        let mut card = link;
        for around in link.ancestors().filter_map(ElementRef::wrap) {
            let other = around
                .select(&links)
                .filter_map(comic_in)
                .any(|other| other != id);
            if other || around.value().name() == "body" || around == root {
                break;
            }
            card = around;
        }
        let named = first(card, "[title]").and_then(|e| e.attr("title"));
        let title = named.map(str::to_owned).or_else(|| {
            let named = first(card, "[class*=\"itle\"]").map(text);
            named.or_else(|| card.select(&links).map(text).find(|t| !t.is_empty()))
        });
        let Some(title) = title.filter(|t| !t.is_empty()) else {
            continue;
        };
        // What is left are lines about it.
        let leaves = card.descendent_elements().filter(|e| {
            !e.children().any(|c| ElementRef::wrap(c).is_some()) && !text(*e).is_empty()
        });
        let lines: Vec<String> = leaves.map(text).filter(|t| *t != title).collect();
        let is_note = |t: &String| {
            ["更新至", "完结", "连载", "共 "]
                .iter()
                .any(|w| t.contains(w))
        };
        let author = first(card, ".footer-text > .text").map(text);
        let rank = |t: &String| t.contains("已下线");
        found.push(Card {
            cover: picture(card).unwrap_or_default(),
            note: lines
                .iter()
                .filter(|t| !rank(t))
                .find(|t| is_note(t))
                .map(|t| note(t))
                .unwrap_or_default(),
            author: author.unwrap_or_default(),
            id,
            title,
            ..Card::default()
        });
    }
    found
}

/// Words of the filters that are the same everywhere.
fn filter_word(site: &str) -> String {
    match site {
        "题材" => "Genre",
        "地区" => "From",
        "进度" => "Status",
        "收费" => "Price",
        "排序" => "Order",
        "全部" => "All",
        "大陆" => "China",
        "日本" => "Japan",
        "韩国" => "Korea",
        "其他" => "Other",
        "连载" => "Ongoing",
        "完结" => "Completed",
        "免费" => "Free",
        "付费" => "Paid",
        "等就免费" => "Free after waiting",
        "人气推荐" => "Popular",
        "更新时间" => "Last updated",
        "上架时间" => "Newest",
        "追漫顺序" => "Last followed",
        "最近阅读" => "Last read",
        "完成等免" => "Free again",
        "今天" => "Today",
        "昨天" => "Yesterday",
        "周一" => "Monday",
        "周二" => "Tuesday",
        "周三" => "Wednesday",
        "周四" => "Thursday",
        "周五" => "Friday",
        "周六" => "Saturday",
        "周日" => "Sunday",
        other => other,
    }
    .to_owned()
}

fn list(html: &str, path: &str) -> Option<List> {
    let doc = Html::parse_fragment(html);
    let root = doc.root_element();
    let options = |of: Vec<ElementRef>| -> (Vec<(String, String)>, usize) {
        let chosen = of.iter().position(|e| {
            let class = e.attr("class").unwrap_or_default();
            class
                .split(' ')
                .any(|c| c == "selected" || c == "enabled" || c.starts_with("_active"))
        });
        let words = of.into_iter().map(text).map(|t| (filter_word(&t), t));
        let words = words.map(|(label, site)| (site, label)).collect();
        (words, chosen.unwrap_or(0))
    };
    let mut choices = Vec::new();
    if path == "updates" {
        let days = root
            .select(&css("[class*=\"_dateSelector\"] button"))
            .collect();
        let (options, chosen) = options(days);
        choices.push(Choice {
            name: String::new(),
            options,
            chosen,
        });
    }
    if path == "classify" {
        for block in root.select(&css(".tag-block")) {
            let (options, chosen) = options(block.select(&css(".style-tag")).collect());
            let name = first(block, ".block-title").map(text).unwrap_or_default();
            choices.push(Choice {
                name: filter_word(&name),
                options,
                chosen,
            });
        }
    }
    if path == "account-center" {
        let (options, chosen) = options(root.select(&css(".pivot-button")).collect());
        if !options.is_empty() {
            choices.push(Choice {
                name: String::new(),
                options,
                chosen,
            });
        }
    }
    let cards = cards_in(root);
    // A page that found nothing says so somewhere; one that changed does not.
    let known = !cards.is_empty()
        || match path {
            "search" => first(root, ".search-list,.keyword-hinter").is_some(),
            "account-center" => true,
            _ => choices.iter().any(|c| !c.options.is_empty()),
        };
    known.then_some(List { choices, cards })
}

fn notice(html: &str) -> Option<Shows> {
    let doc = Html::parse_fragment(html);
    let said = first(doc.root_element(), ".season-limitation p").map(text)?;
    Some(Shows::Notice(Gate::from_words(&said)))
}

fn comic(id: &str, html: &str) -> Option<Comic> {
    let doc = Html::parse_fragment(html);
    let root = doc.root_element();
    let info = first(root, ".manga-info")?;
    let part = |selector: &str| first(info, selector).map(text).unwrap_or_default();
    let title = Some(part(".manga-title")).filter(|t| !t.is_empty())?;
    let chapters: Vec<Chapter> = root
        .select(&css(".episode-list .list-data .list-item"))
        .map(|e| Chapter {
            number: first(e, ".short-title").map(text).unwrap_or_default(),
            name: first(e, ".title").map(text).unwrap_or_default(),
            locked: first(e, ".locked").is_some(),
        })
        .collect();
    let styles: Vec<String> = info.select(&css(".manga-styles")).map(text).collect();
    let tags = styles.iter().flat_map(|t| t.split([' ', ',', '，', '/']));
    let tags = tags.map(str::to_owned);
    let whole = first(root, ".manga-description").map(text);
    // The button slides from *follow* to *followed*.
    let slid = first(info, ".do-favourite [style*=\"translate\"]").and_then(|e| {
        let style = e.attr("style")?.split_once("translate(")?.1;
        let down = style.split([',', ')']).nth(1)?;
        Some(
            down.trim()
                .trim_start_matches('-')
                .starts_with(|c: char| ('1'..='9').contains(&c)),
        )
    });
    Some(Comic {
        card: Card {
            id: id.to_owned(),
            title,
            cover: first(root, ".manga-cover")
                .and_then(picture)
                .unwrap_or_default(),
            note: note(&part(".last-update")),
            author: part(".author-name"),
            tags: tags.filter(|t| !t.is_empty()).take(4).collect(),
            summary: Some(part(".introduction-text"))
                .filter(|t| !t.is_empty())
                .or(whole)
                .unwrap_or_default(),
            wide: None,
        },
        schedule: part(".update-schedule"),
        followed: slid.unwrap_or(false),
        chapters,
    })
}

// ---------------------------------------------------------------- chapters

/// How far the user is in a chapter.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Read {
    #[default]
    Not,
    /// Part of it, up to 1.
    Partly(f32),
    Done,
    /// The site did not offer it here lately.
    Unavailable,
}

/// One row of a comic's chapters, with what 夜读 knows about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub chapter: Chapter,
    pub read: Read,
    /// The address, when it was opened before.
    pub id: Option<String>,
    /// The mark it got as read before it was opened.
    pub mark: Option<String>,
    pub new: bool,
}

/// How long a chapter counts as unavailable: people travel.
const BLOCKED: i64 = 7 * 24 * 60 * 60 * 1000;

/// `seen`: how many chapters there were at the last visit.
pub fn rows(comic: &Comic, known: &[SiteChapter], seen: Option<usize>, now: i64) -> Vec<Row> {
    let all = comic.chapters.iter().enumerate();
    all.map(|(n, chapter)| {
        // A chapter can be renamed, and two can have the same number.
        let numbered = |c: &&Chapter| c.number == chapter.number;
        let alone = comic.chapters.iter().filter(numbered).count() == 1;
        let mut same = known
            .iter()
            .filter(|k| k.number == chapter.number && (alone || k.name == chapter.name));
        let mark = same.clone().find(|k| k.is_only_marked());
        let found = same.find(|k| !k.is_only_marked());
        Row {
            read: match found {
                Some(k) if k.blocked.is_some_and(|at| now - at < BLOCKED) => Read::Unavailable,
                Some(k) if k.finished => Read::Done,
                _ if mark.is_some() => Read::Done,
                Some(k) if k.pages > 0 && k.page > 0 => {
                    Read::Partly((k.page as f32 / k.pages as f32).min(1.0))
                }
                _ => Read::Not,
            },
            id: found.map(|k| k.id.clone()),
            mark: mark.map(|k| k.id.clone()),
            new: seen.is_some_and(|seen| seen > 0 && n >= seen),
            chapter: chapter.clone(),
        }
    })
    .collect()
}

/// Marks a chapter read or unread. The site shows no address before a chapter
/// is opened; until then the mark is kept under the chapter's name.
pub fn mark(store: &Store, comic: &str, row: &Row, read: bool) -> Result<(), String> {
    if let Some(id) = &row.id {
        store.finish_site_chapter(SITE, comic, id, read)?;
    } else if read {
        store.mark_site_chapter(SITE, comic, &row.chapter.number, &row.chapter.name)?;
    }
    match &row.mark {
        Some(mark) if !read => store.unmark_site_chapter(SITE, comic, mark),
        _ => Ok(()),
    }
}

/// The chapter to go on with: the one read last, or when that is finished the
/// next one that is not. Counted from 0.
pub fn go_on(rows: &[Row], last: Option<&SiteChapter>) -> usize {
    let last = last.and_then(|last| {
        let at = rows
            .iter()
            .position(|r| r.id.as_deref() == Some(&last.id))?;
        Some((at, last.finished))
    });
    let from = match last {
        Some((at, false)) => return at,
        Some((at, true)) => at,
        // Only marked so far.
        None => match rows.iter().rposition(|r| r.mark.is_some()) {
            Some(at) => at,
            None => return 0,
        },
    };
    let next = rows
        .iter()
        .skip(from + 1)
        .position(|r| r.read != Read::Done);
    next.map_or(from, |n| from + 1 + n)
}

#[cfg(test)]
mod tests;
