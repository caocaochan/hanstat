//! Reading time in comics: what is open is told to the shared clock once a
//! second, and what it returns is stored beside the books' sessions.

use gpui::{Context, StatefulInteractiveElement};
use hanstat::reading_stats as rs;
use hanstat_comics::sitting::{Clock, Now, Open, Seen, book_id};
use std::time::{Duration, SystemTime};

use crate::{app::YeduApp, components::menu_row, icons::Icon, theme::YeduTheme};

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.unwrap_or(Duration::ZERO).as_millis() as u64
}

impl YeduApp {
    /// The comic on the screen, for its reading time.
    fn comic_read(&self) -> Option<Open<'_>> {
        // Words looked up are something the reader does.
        let popup = self.active_lookup.as_ref();
        let popup = popup.map(|l| (l.chapter_idx, l.para_idx, l.byte_start));
        let popup = format!("{popup:?} {}", self.popup_children.len());
        let away = self.active_modal.is_some();
        if let Some(c) = self.comic_shown() {
            let texts = c.shown().flat_map(|page| {
                let bubbles = c.words.get(&page).map(|w| w.bubbles.iter());
                let text = move |b| (page.to_string(), words_of(b));
                bubbles.into_iter().flatten().map(text)
            });
            return Some(Open {
                book: book_id(&c.comic.id),
                title: c.comic.title.clone(),
                seen: Seen {
                    place: format!("{:?} {popup}", c.place()),
                    texts: texts.collect(),
                    lang: c.lang,
                    away,
                },
            });
        }
        let page = self.web_shown()?;
        let texts = page.words.bubbles.iter().map(words_of);
        if let Some(c) = page.chapter() {
            let at = page.url.clone();
            return Some(Open {
                book: book_id(&format!("bilibili:{}", c.reader.comic)),
                title: c.reader.title.clone(),
                seen: Seen {
                    place: format!("{at} {} {popup}", page.moved()),
                    texts: texts.map(|t| (at.clone(), t)).collect(),
                    lang: page.lang,
                    away: away || !c.is_ready() || c.gate.is_some(),
                },
            });
        }
        // Most of what a website shows is not a comic. Time counts where there
        // is text in pictures.
        let site = hanstat_comics::web::site(&page.url)?;
        Some(Open {
            book: book_id(&format!("web:{site}")),
            title: site,
            seen: Seen {
                place: format!("{} {} {popup}", page.url, page.moved()),
                texts: texts.map(|t| (page.url.clone(), t)).collect(),
                lang: page.lang,
                away: away || page.words.bubbles.is_empty(),
            },
        })
    }

    /// Once a second. Says whether the menu that shows the time is out of date.
    pub fn tick_comic_clock(&mut self) -> bool {
        let mut clock = std::mem::take(&mut self.comic_clock);
        let before = (clock.running(), clock.summary());
        let ms = now_ms();
        let now = rs::with(|s| Now {
            ms,
            day: rs::day_of(ms / 1000, &s.settings),
            idle_mins: s.settings.idle_mins,
            auto_start: s.settings.auto_start,
        });
        let done = clock.tick(self.comic_read(), now);
        self.comic_clock = clock;
        if !done.is_empty() {
            for session in &done {
                rs::put_comic_session(session);
            }
            let _ = rs::save();
            self.store.refresh_reading_summary();
        }
        before != (self.comic_clock.running(), self.comic_clock.summary())
    }

    /// Whether a menu with the time in it is open.
    pub fn comic_menu_open(&self) -> bool {
        let page = self.web_shown();
        let panel = page.and_then(|p| p.chapter()).and_then(|c| c.panel);
        self.comic_shown().is_some_and(|c| c.menu.is_some())
            || page.is_some() && self.web.menu.is_some()
            || panel.is_some()
    }

    /// Before the app closes.
    pub fn save_comic_clock(&mut self) {
        if let Some(session) = self.comic_clock.save(now_ms()) {
            rs::put_comic_session(&session);
            let _ = rs::save();
        }
    }
}

fn words_of(b: &hanstat_comics::reading::PageBubble) -> &str {
    &b.bubble.text
}

/// The time of this session in a comic's menu, with the button that stops it.
pub fn clock_row(
    clock: &Clock,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> impl gpui::IntoElement + use<> {
    let which = if clock.running() {
        Icon::Pause
    } else {
        Icon::Play
    };
    let label = format!("Reading time · {}", clock.summary());
    menu_row("comic-clock", label, Some(which), None, th).on_click(cx.listener(|app, _, _, cx| {
        app.comic_clock.toggle(now_ms());
        cx.notify();
    }))
}
