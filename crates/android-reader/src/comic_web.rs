//! *Read on the web* on Android. Kotlin has the browser and its pictures;
//! what the page's script says, and the text of the site, are
//! `hanstat_comics::web`, as on the desktop.

use crate::ReaderError;
use crate::comic_files::ComicShelf;
use crate::comics::{ComicReader, ComicRect, ComicText, direction, korean_spacing, lang, rgb};
use hanstat_comics::bubbles::Bubble;
use hanstat_comics::drawn::{self, Drawn};
use hanstat_comics::reading::PageBubble;
use hanstat_comics::shelf::Shelf;
use hanstat_comics::store::WebPlace;
use hanstat_comics::web::{self, Message, Part, View, WebText};
use hanstat_comics::{card, picture};
use hanstat_ocr::{Engine, Page};
use hanstat_reading_core::lang::Lang;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

fn failed(detail: String) -> ReaderError {
    ReaderError::Open { detail }
}

/// Runs in every page.
#[uniffi::export]
pub fn comic_web_script() -> String {
    web::SCRIPT.to_owned()
}

/// Whether an address may be opened: websites only.
#[uniffi::export]
pub fn comic_web_allowed(url: String) -> bool {
    web::allowed(&url)
}

/// The page for computers, where the one for phones is of no use.
#[uniffi::export]
pub fn comic_web_desktop_page(url: String) -> Option<String> {
    web::desktop_page(&url)
}

/// What was typed, as an address or a search.
#[uniffi::export]
pub fn comic_web_address(typed: String) -> Option<String> {
    web::address(&typed)
}

/// `example.com`, as it is shown.
#[uniffi::export]
pub fn comic_web_host(url: String) -> Option<String> {
    web::host(&url).map(str::to_owned)
}

/// A page the user kept or visited.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicWebPlace {
    pub url: String,
    pub title: String,
}

fn places(found: Vec<WebPlace>) -> Vec<ComicWebPlace> {
    let place = |p: WebPlace| ComicWebPlace {
        url: p.url,
        title: p.title,
    };
    found.into_iter().map(place).collect()
}

#[uniffi::export]
impl ComicShelf {
    pub fn web_bookmarks(&self) -> Result<Vec<ComicWebPlace>, ReaderError> {
        let found = self.0.store().and_then(|s| s.bookmarks());
        found.map(places).map_err(failed)
    }

    /// The last page of each site, the last visited first.
    pub fn web_visited(&self) -> Result<Vec<ComicWebPlace>, ReaderError> {
        let found = self.0.store().and_then(|s| s.visited());
        found.map(places).map_err(failed)
    }

    /// Without a title the bookmark is taken away.
    pub fn web_bookmark(&self, url: String, title: Option<String>) -> Result<(), ReaderError> {
        let store = self.0.store().map_err(failed)?;
        store.bookmark(&url, title.as_deref()).map_err(failed)
    }

    pub fn web_visit(&self, url: String, title: String) -> Result<(), ReaderError> {
        let store = self.0.store().map_err(failed)?;
        store.visit(&url, &title).map_err(failed)
    }

    /// The language the user chose for a site.
    pub fn web_language(&self, url: String) -> Option<String> {
        self.0.store().and_then(|s| s.site_language(&url)).ok()?
    }

    pub fn web_set_language(&self, url: String, language: String) -> Result<(), ReaderError> {
        let store = self.0.store().map_err(failed)?;
        store.set_site_language(&url, &language).map_err(failed)
    }

    /// Forgets the visits and the text of one site, or of all. Bookmarks stay.
    pub fn web_forget(&self, url: Option<String>) -> Result<(), ReaderError> {
        let site = url.as_deref().map(|u| web::site(u).unwrap_or_default());
        self.0.texts().map_err(failed)?.forget_web(site.as_deref());
        let store = self.0.store().map_err(failed)?;
        store.forget_sites(url.as_deref()).map_err(failed)
    }

    pub fn web_page(&self) -> Arc<ComicWebPage> {
        Arc::new(ComicWebPage {
            shelf: Arc::clone(&self.0),
            state: Mutex::default(),
        })
    }
}

/// What a page said, checked. Everything else is dropped.
#[derive(uniffi::Enum)]
pub enum ComicWebEvent {
    Moved {
        scrolled: bool,
    },
    /// It stands still. `width` is that of the page's view in its own pixels;
    /// `same` when every picture is where it was the last time.
    Still {
        width: f32,
        same: bool,
    },
    /// Text of the page itself, and the character that was asked about.
    Text {
        text: Arc<ComicText>,
        offset: u32,
    },
}

#[derive(Default)]
struct State {
    texts: WebText,
    view: Option<View>,
    drawn: Drawn,
    /// Pictures looked for among what was read on earlier visits.
    asked: HashSet<String>,
}

/// The website that is open.
#[derive(uniffi::Object)]
pub struct ComicWebPage {
    shelf: Arc<Shelf>,
    state: Mutex<State>,
}

/// Parts of the page to be read, as it is on the screen now.
#[derive(uniffi::Object)]
pub struct ComicWebShot {
    view: View,
    parts: Vec<Part>,
}

#[uniffi::export]
impl ComicWebShot {
    /// In the page's own pixels.
    pub fn parts(&self) -> Vec<ComicRect> {
        self.parts.iter().map(|p| p.rect.into()).collect()
    }
}

fn read_by(lang: Lang) -> String {
    format!("{}|{}", Engine::PpOcr.id(lang), lang.tag())
}

fn alone(bubble: Bubble) -> PageBubble {
    PageBubble {
        bubble,
        key: String::new(),
        corrected: false,
    }
}

impl ComicWebPage {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[uniffi::export]
impl ComicWebPage {
    /// `json` comes from the page and is not to be trusted.
    pub fn message(&self, json: String) -> Option<ComicWebEvent> {
        match web::message(&json)? {
            Message::Moved(scrolled) => Some(ComicWebEvent::Moved { scrolled }),
            Message::View(view) => {
                let state = &mut *self.state();
                let now = Some(state.drawn.told(&view));
                let same = state.view == now;
                state.view = now;
                let width = view.width;
                Some(ComicWebEvent::Still { width, same })
            }
            Message::Text(bubble, byte) => {
                let text = ComicText::new(vec![alone(bubble)]);
                let offset = text.offset(0, byte);
                Some(ComicWebEvent::Text { text, offset })
            }
            // A finger is told by the screen itself.
            Message::Point { .. } | Message::Left | Message::Down | Message::Keys(_) => None,
        }
    }

    /// Whether a tap here is for the words: the picture is about as wide as the
    /// screen, as a comic's page is. A smaller one is more likely a link.
    pub fn is_comic_page(&self, x: f32, y: f32) -> bool {
        let state = self.state();
        state.view.as_ref().is_some_and(|v| {
            v.pictures.iter().any(|p| {
                let r = p.rect;
                r.x1 - r.x0 >= v.width * 0.6 && x >= r.x0 && x <= r.x1 && y >= r.y0 && y <= r.y1
            })
        })
    }

    /// Another language.
    pub fn clear(&self) {
        let mut state = self.state();
        state.texts.clear();
        state.asked.clear();
    }

    /// Leaves nothing of the last page.
    pub fn leave(&self) {
        *self.state() = State::default();
    }

    /// What has to be read before every word on the screen is known. Looks
    /// first among what was read on earlier visits.
    pub fn unread(
        &self,
        url: String,
        language: String,
    ) -> Result<Option<Arc<ComicWebShot>>, ReaderError> {
        let lang = lang(&language)?;
        let (view, new) = {
            let mut state = self.state();
            let Some(view) = state.view.clone() else {
                return Ok(None);
            };
            let names = view.pictures.iter().map(|p| p.name.clone());
            let new: Vec<String> = names
                .filter(|n| WebText::lasts(n) && state.asked.insert(n.clone()))
                .collect();
            (view, new)
        };
        if !new.is_empty()
            && let Ok(cache) = self.shelf.texts()
        {
            let site = web::site(&url).unwrap_or_default();
            for name in new {
                if let Some(text) = cache.web_text(&site, &name, &read_by(lang)) {
                    self.state().texts.put(&name, text);
                }
            }
        }
        let parts = self.state().texts.parts(&view);
        Ok((!parts.is_empty()).then(|| Arc::new(ComicWebShot { view, parts })))
    }

    /// Reads one part of a shot (blocking). `rgba` as in
    /// [`ComicReader::read_picture`].
    #[allow(clippy::too_many_arguments)]
    pub fn read(
        &self,
        shot: Arc<ComicWebShot>,
        part: u32,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        language: String,
        reader: Arc<ComicReader>,
    ) -> Result<(), ReaderError> {
        let lang = lang(&language)?;
        let Some(part) = shot.parts.get(part as usize) else {
            return Ok(());
        };
        let page = Page::new(width, height, rgb(&rgba)).map_err(failed)?;
        drop(rgba);
        let lines = reader.lines(&page, lang).map_err(failed)?;
        let lines = web::lines_on_page(lines, part, width);
        self.state().texts.merge(&shot.view, part, lines);
        Ok(())
    }

    /// After every part was read: keeps the text for the next visit.
    pub fn keep(&self, shot: Arc<ComicWebShot>, url: String, language: String) {
        let (Ok(lang), Ok(cache)) = (lang(&language), self.shelf.texts()) else {
            return;
        };
        let site = web::site(&url).unwrap_or_default();
        for p in shot
            .view
            .pictures
            .iter()
            .filter(|p| WebText::lasts(&p.name))
        {
            let text = self.state().texts.get(&p.name).cloned();
            if let Some(text) = text {
                cache.keep_web_text(&site, &p.name, &read_by(lang), &text);
            }
        }
    }

    /// Whether the page draws something itself, and what it is has to be seen.
    pub fn asks(&self) -> bool {
        self.state().drawn.asks()
    }

    /// The names of the pictures: another page has others.
    pub fn shown(&self) -> Vec<String> {
        let state = self.state();
        let pictures = state.view.iter().flat_map(|v| &v.pictures);
        pictures.map(|p| p.name.clone()).collect()
    }

    /// Whether it can go on moving without saying so.
    pub fn is_fixed(&self) -> bool {
        self.state().drawn.any_fixed()
    }

    /// Whether [`Self::look`] wants every picture that is taken.
    pub fn is_drawn(&self) -> bool {
        self.state().drawn.any()
    }

    /// Finds out what the page draws, so that text that was read there is known
    /// again. `rgba` is the whole view as it is on the screen. `true` when it
    /// was not what was thought.
    pub fn look(&self, width: u32, height: u32, rgba: Vec<u8>) -> bool {
        let state = &mut *self.state();
        let now = Some(state.drawn.look(&rgba, width, height));
        let new = state.view != now;
        state.view = now;
        new
    }

    /// The panels on the screen, in the page's own pixels. Of a strip only
    /// those that are there from end to end.
    pub fn frames(&self, width: u32, height: u32, rgba: Vec<u8>) -> Vec<ComicRect> {
        let view = self.state().drawn.told_last().clone();
        let found = drawn::frames(&view, width, height, &rgba);
        found.into_iter().map(ComicRect::from).collect()
    }

    /// The panel around a text, for an Anki card: a JPEG. The picture is all
    /// of the view, as for [`Self::frames`].
    pub fn card_picture(
        &self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        text: ComicRect,
    ) -> Result<Vec<u8>, ReaderError> {
        let view = self.state().drawn.told_last().clone();
        let photo = picture::from_rgba(width, height, rgba).map_err(failed)?;
        card::of_view(&photo, &view, &text.into()).map_err(failed)
    }

    /// Reading failed: not tried again until the page moves.
    pub fn give_up(&self, shot: Arc<ComicWebShot>) {
        self.state().texts.give_up(&shot.view);
    }

    /// The words of the pictures on the screen, in the page's own pixels.
    pub fn text(&self, language: String) -> Result<Option<Arc<ComicText>>, ReaderError> {
        let lang = lang(&language)?;
        let state = self.state();
        let Some(view) = &state.view else {
            return Ok(None);
        };
        let spaces = korean_spacing(lang);
        let found = state
            .texts
            .bubbles(view, lang, direction(lang == Lang::Ja), &*spaces);
        Ok(Some(ComicText::new(found.into_iter().map(alone).collect())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_heard_and_then_read() {
        let dir = std::env::temp_dir().join(format!("yedu-web-{}", std::process::id()));
        let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
        std::fs::create_dir_all(dir.join("data")).unwrap();
        let shelf = ComicShelf::new(at("data"), at("cache"));
        let page = shelf.web_page();
        let unread = || page.unread("https://a.example/1".into(), "zh".into());
        assert!(unread().unwrap().is_none());
        assert!(
            page.message(r#"{"k":"keys","m":2,"key":"o"}"#.into())
                .is_none()
        );
        let view = r#"{"k":"view","w":400,"h":800,"d":3,"fresh":false,"pics":[["https://a.example/1.jpg",0,100,400,600]]}"#;
        for again in [false, true] {
            let Some(ComicWebEvent::Still { width, same, .. }) = page.message(view.into()) else {
                panic!()
            };
            assert_eq!((width, same), (400.0, again));
        }
        assert!(page.is_comic_page(200.0, 300.0) && !page.is_comic_page(200.0, 50.0));
        let shot = unread().unwrap().unwrap();
        assert_eq!(shot.parts().len(), 1);
        page.give_up(Arc::clone(&shot));
        assert!(unread().unwrap().is_none());
        page.clear();
        assert!(unread().unwrap().is_some());

        let text = r#"{"k":"text","x":25,"y":5,"t":"去北京","b":[[0,0,20,20],[20,0,40,20],[40,0,60,20]],"v":false}"#;
        let Some(ComicWebEvent::Text { text, offset }) = page.message(text.into()) else {
            panic!()
        };
        assert_eq!((offset, text.bubbles()[0].text.as_str()), (1, "去北京"));

        // A backup has the bookmarks, also without a comic.
        assert!(shelf.backup().unwrap().is_none());
        let url = || "https://a.example/1".to_owned();
        shelf.web_bookmark(url(), Some("A".into())).unwrap();
        assert!(shelf.backup().unwrap().is_some());
        shelf.web_visit(url(), "A".into()).unwrap();
        shelf.web_set_language(url(), "ja".into()).unwrap();
        assert_eq!(shelf.web_language(url()).as_deref(), Some("ja"));
        shelf.web_forget(None).unwrap();
        assert_eq!(shelf.web_language(url()), None);
        assert_eq!(shelf.web_bookmarks().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
