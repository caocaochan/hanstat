//! `comics.sqlite`: the comics someone added, where they stopped, how each is
//! shown, and their corrections of recognised text. The files themselves stay
//! where they are.

use hanstat_reading_core::cover::CoverMark;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::path::Path;

const VERSION: i32 = 1;
const SCHEMA: &str = "
CREATE TABLE comics(
 id TEXT PRIMARY KEY,
 title TEXT NOT NULL,
 series TEXT NOT NULL,
 series_key TEXT NOT NULL,
 volume TEXT NOT NULL,
 lang TEXT,
 rtl INTEGER NOT NULL,
 mode TEXT NOT NULL,
 shift INTEGER NOT NULL DEFAULT 0,
 pages INTEGER NOT NULL,
 kind TEXT NOT NULL,
 location TEXT NOT NULL,
 copied INTEGER NOT NULL DEFAULT 0,
 text TEXT,
 volume_uuid TEXT,
 added INTEGER NOT NULL,
 opened INTEGER,
 finished INTEGER,
 page INTEGER NOT NULL DEFAULT 0,
 offset REAL NOT NULL DEFAULT 0,
 changed INTEGER NOT NULL
) STRICT;
CREATE INDEX by_volume ON comics(volume_uuid);
CREATE TABLE corrections(
 comic TEXT NOT NULL REFERENCES comics(id) ON DELETE CASCADE ON UPDATE CASCADE,
 page INTEGER NOT NULL,
 bubble TEXT NOT NULL,
 text TEXT NOT NULL,
 changed INTEGER NOT NULL,
 PRIMARY KEY(comic,page,bubble)
) STRICT, WITHOUT ROWID;
";

/// Websites comics are read on. Added later without a new version, so that an
/// older 夜读 still opens the list. What was visited stays on this device.
const WEB: &str = "
CREATE TABLE IF NOT EXISTS bookmarks(
 url TEXT PRIMARY KEY, title TEXT NOT NULL, added INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS sites(
 site TEXT PRIMARY KEY, lang TEXT, url TEXT NOT NULL, title TEXT NOT NULL, visited INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS site_comics(
 site TEXT NOT NULL, id TEXT NOT NULL, title TEXT NOT NULL, cover TEXT NOT NULL,
 chapters INTEGER NOT NULL, opened INTEGER NOT NULL, PRIMARY KEY(site,id)
) STRICT;
CREATE TABLE IF NOT EXISTS site_chapters(
 site TEXT NOT NULL, comic TEXT NOT NULL, id TEXT NOT NULL, number TEXT NOT NULL, name TEXT NOT NULL,
 page INTEGER NOT NULL, part REAL NOT NULL, pages INTEGER NOT NULL, finished INTEGER NOT NULL,
 blocked INTEGER, opened INTEGER NOT NULL, changed INTEGER NOT NULL DEFAULT 0,
 PRIMARY KEY(site,comic,id)
) STRICT;
CREATE TABLE IF NOT EXISTS gone(
 kind TEXT NOT NULL, what TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(kind,what)
) STRICT, WITHOUT ROWID;
";

/// A page the user keeps, or the last one opened on a site.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WebPlace {
    pub url: String,
    pub title: String,
    /// When it was added or visited.
    pub at: i64,
}

/// How pages are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Single,
    Spread,
    /// One long picture, as most comics made for phones.
    Strip,
}

impl Mode {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Spread => "spread",
            Self::Strip => "strip",
        }
    }

    pub fn from_tag(tag: &str) -> Self {
        match tag {
            "spread" => Self::Spread,
            "strip" => Self::Strip,
            _ => Self::Single,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Comic {
    /// [`crate::book::Book::id`].
    pub id: String,
    pub title: String,
    pub series: String,
    /// Comics with the same one are volumes of one series.
    pub series_key: String,
    /// Volume and chapter in tenths, as `hanstat_reading_core::series` has it.
    pub volume: Vec<u32>,
    /// `None` when nothing told it yet.
    pub lang: Option<String>,
    pub right_to_left: bool,
    pub mode: Mode,
    /// A cover or a double page put the pairs of a spread out of step.
    pub shift: bool,
    pub pages: u32,
    pub kind: String,
    /// A path, or a document address on Android.
    pub location: String,
    /// `location` is 夜读's own copy.
    pub copied: bool,
    /// Mokuro's text, if it has any.
    pub text: Option<String>,
    pub volume_uuid: Option<String>,
    /// Milliseconds since 1970, as all times here.
    pub added: i64,
    pub opened: Option<i64>,
    pub finished: Option<i64>,
    pub page: u32,
    /// How far down the page, 0 to 1. Only for a strip.
    pub offset: f32,
    /// When the place last changed.
    #[serde(default)]
    pub placed: i64,
    /// When the user last changed the title or how it is shown; 0 for never.
    pub changed: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// When the user last changed the author. Not `changed`: an older 夜读
    /// sends the list on without the fields it does not know.
    #[serde(default)]
    pub author_at: i64,
    /// The cover the user chose; its time is its own as well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<CoverMark>,
}

impl Comic {
    fn is_valid(&self) -> bool {
        let id = self.id.len() == 64 && self.id.bytes().all(|b| b.is_ascii_hexdigit());
        id && self.pages > 0
    }

    /// Before 2026.12.24 only `opened` told when the place changed.
    fn stamp(&self) -> i64 {
        self.placed.max(self.opened.unwrap_or(0))
    }

    /// "Volume 2", from the number the title or the file has.
    pub fn volume_name(&self) -> Option<String> {
        let label = hanstat_reading_core::series::volume_label(&self.volume);
        match label.as_str() {
            "" | "0" => None,
            "final" => Some("Final volume".into()),
            "extra" => Some("Extra volume".into()),
            _ => Some(format!("Volume {label}")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    pub comic: String,
    pub page: u32,
    /// Which bubble, as the reader names it.
    pub bubble: String,
    pub text: String,
    pub changed: i64,
}

/// What a backup holds. Newer fields must have a default.
#[derive(Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    comics: Vec<Comic>,
    corrections: Vec<Correction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bookmarks: Vec<WebPlace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    site_comics: Vec<SiteComic>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    site_chapters: Vec<SiteChapter>,
    /// Only for a sync.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    gone: Vec<Gone>,
}

/// Something that was taken away, so that a sync does not bring it back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Gone {
    kind: String,
    what: String,
    at: i64,
}

/// A comic read on a site 夜读 has screens for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SiteComic {
    pub site: String,
    pub id: String,
    pub title: String,
    pub cover: String,
    /// How many there were at the last visit.
    pub chapters: u32,
    /// 0 until a chapter was read.
    pub opened: i64,
}

/// A chapter of it that was opened, or marked as read before that.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SiteChapter {
    pub site: String,
    pub comic: String,
    pub id: String,
    pub number: String,
    pub name: String,
    /// From 1, and how much of it is above the view.
    pub page: u32,
    pub part: f32,
    pub pages: u32,
    pub finished: bool,
    /// When the site last said that it is not offered here. Not in backups:
    /// it is about this place.
    #[serde(skip)]
    pub blocked: Option<i64>,
    pub opened: i64,
    /// When it was last marked by hand.
    #[serde(default)]
    pub changed: i64,
}

impl SiteChapter {
    fn stamp(&self) -> i64 {
        self.opened.max(self.changed)
    }

    /// Marked as read, but never opened: its address is not known.
    pub fn is_only_marked(&self) -> bool {
        self.id.starts_with('?')
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    New,
    /// It was there already; its place and settings stay.
    Known,
    /// The same volume with other pictures, such as a smaller copy. It keeps
    /// the place of the one it replaces.
    Replaced,
}

pub struct Store {
    db: Connection,
    /// The name a damaged file was kept under when this one was begun.
    pub set_aside: Option<String>,
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn text(e: rusqlite::Error) -> String {
    format!("The list of comics cannot be used ({e}).")
}

fn is_damage(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
    )
}

impl Store {
    /// A damaged file is renamed and kept, never overwritten.
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        match connect(path) {
            Ok(db) => Ok(Self {
                db: db?,
                set_aside: None,
            }),
            Err(e) if is_damage(&e) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let kept = format!("{name}.unreadable-{}", now());
                std::fs::rename(path, path.with_file_name(&kept)).map_err(|e| e.to_string())?;
                for part in ["-wal", "-shm"] {
                    let _ = std::fs::rename(
                        path.with_file_name(format!("{name}{part}")),
                        path.with_file_name(format!("{kept}{part}")),
                    );
                }
                Ok(Self {
                    db: connect(path).map_err(text)??,
                    set_aside: Some(kept),
                })
            }
            Err(e) => Err(text(e)),
        }
    }

    /// Last opened first, then last added.
    pub fn list(&self) -> Result<Vec<Comic>, String> {
        self.listed("location<>''")
    }

    /// Comics on the user's other devices whose file was not added here. Their
    /// place waits for it.
    pub fn elsewhere(&self) -> Result<Vec<Comic>, String> {
        self.listed("location=''")
    }

    fn listed(&self, which: &str) -> Result<Vec<Comic>, String> {
        let mut query = self
            .db
            .prepare(&format!(
                "SELECT * FROM comics WHERE {which} ORDER BY coalesce(opened,added) DESC, id"
            ))
            .map_err(text)?;
        let rows = query.query_map([], comic).map_err(text)?;
        rows.collect::<Result<_, _>>().map_err(text)
    }

    pub fn get(&self, id: &str) -> Result<Option<Comic>, String> {
        self.db
            .query_row("SELECT * FROM comics WHERE id=?1", [id], comic)
            .optional()
            .map_err(text)
    }

    /// The volume or chapter to read after this one.
    pub fn after(&self, comic: &Comic) -> Result<Option<Comic>, String> {
        if comic.volume.is_empty() || comic.series_key.is_empty() {
            return Ok(None);
        }
        let mut later = self.list()?;
        later.retain(|c| c.series_key == comic.series_key && c.volume > comic.volume);
        Ok(later.into_iter().min_by(|a, b| a.volume.cmp(&b.volume)))
    }

    /// Adds a comic, or takes note of where a known one is now.
    pub fn add(&mut self, new: &Comic) -> Result<Added, String> {
        let known = self.get(&new.id)?;
        let tx = self.db.transaction().map_err(text)?;
        let mut added = Added::Known;
        // Only another device had it until now.
        let arrives = known.as_ref().is_some_and(|k| k.location.is_empty());
        if known.is_none() {
            let earlier: Option<String> = new
                .volume_uuid
                .as_deref()
                .filter(|u| !u.is_empty())
                .and_then(|u| {
                    tx.query_row(
                        "SELECT id FROM comics WHERE volume_uuid=?1 AND pages=?2",
                        params![u, new.pages],
                        |r| r.get(0),
                    )
                    .optional()
                    .transpose()
                })
                .transpose()
                .map_err(text)?;
            added = match earlier {
                Some(old) => {
                    tx.execute("UPDATE comics SET id=?1 WHERE id=?2", [&new.id, &old])
                        .map_err(text)?;
                    Added::Replaced
                }
                None => {
                    insert(&tx, new).map_err(text)?;
                    Added::New
                }
            };
        }
        if added != Added::New {
            tx.execute(
                "UPDATE comics SET location=?2, copied=?3, kind=?4, text=coalesce(?5,text),
                 volume_uuid=coalesce(?6,volume_uuid),
                 author=iif(author_at=0 AND author='',?7,author) WHERE id=?1",
                params![
                    new.id,
                    new.location,
                    new.copied,
                    new.kind,
                    new.text,
                    new.volume_uuid,
                    new.author
                ],
            )
            .map_err(text)?;
        }
        if arrives {
            let sql = "UPDATE comics SET added=?2 WHERE id=?1";
            tx.execute(sql, params![new.id, new.added]).map_err(text)?;
            added = Added::New;
        }
        tx.commit().map_err(text)?;
        Ok(added)
    }

    /// Where the file is now, after a move, a copy, or finding it again.
    pub fn set_location(&self, id: &str, location: &str, copied: bool) -> Result<(), String> {
        self.set(
            "UPDATE comics SET location=?2, copied=?3 WHERE id=?1",
            params![id, location, copied],
        )
    }

    pub fn set_text(&self, id: &str, file: Option<&str>, uuid: Option<&str>) -> Result<(), String> {
        self.set(
            "UPDATE comics SET text=?2, volume_uuid=coalesce(?3,volume_uuid) WHERE id=?1",
            params![id, file, uuid],
        )
    }

    /// Reading to the end marks a comic as finished; going back does not
    /// take that away.
    pub fn set_place(&self, id: &str, page: u32, offset: f32) -> Result<(), String> {
        self.set(
            "UPDATE comics SET page=min(?2,pages-1), offset=?3, opened=?4, placed=?4,
             finished=CASE WHEN ?2>=pages-1 THEN coalesce(finished,?4) ELSE finished END
             WHERE id=?1",
            params![id, page, offset.clamp(0.0, 1.0), now()],
        )
    }

    pub fn set_finished(&self, id: &str, finished: bool) -> Result<(), String> {
        if !finished {
            return self.gone(FINISHED, &[id]);
        }
        let at = added_at(&self.db, FINISHED, id).map_err(text)?;
        self.set("UPDATE comics SET finished=?2 WHERE id=?1", params![id, at])
    }

    /// As if it had never been opened.
    pub fn set_unread(&self, id: &str) -> Result<(), String> {
        self.set(
            "UPDATE comics SET page=0, offset=0, opened=NULL, placed=?2 WHERE id=?1",
            params![id, now()],
        )?;
        self.gone(FINISHED, &[id])
    }

    /// Takes something away here, and with the next sync everywhere.
    fn gone(&self, kind: &str, what: &[&str]) -> Result<(), String> {
        let gone = Gone {
            kind: kind.into(),
            what: key(what),
            at: now(),
        };
        take_gone(&self.db, &gone).map_err(text)
    }

    /// Another file with another number of pages took a comic's place.
    pub fn set_pages(&self, id: &str, pages: u32) -> Result<(), String> {
        self.set(
            "UPDATE comics SET pages=?2, page=min(page,?2-1) WHERE id=?1",
            params![id, pages.max(1)],
        )
    }

    /// Title, series, language and how it is shown.
    pub fn set_details(&self, c: &Comic) -> Result<(), String> {
        self.set(
            "UPDATE comics SET title=?2, series=?3, series_key=?4, volume=?5, lang=?6, rtl=?7,
             mode=?8, shift=?9, changed=?10 WHERE id=?1",
            params![
                c.id,
                c.title,
                c.series,
                c.series_key,
                numbers(&c.volume),
                c.lang,
                c.right_to_left,
                c.mode.tag(),
                c.shift,
                now()
            ],
        )
    }

    fn set(&self, sql: &str, values: impl rusqlite::Params) -> Result<(), String> {
        match self.db.execute(sql, values).map_err(text)? {
            0 => Err("This comic is no longer in the list.".into()),
            _ => Ok(()),
        }
    }

    pub fn set_author(&self, id: &str, author: &str) -> Result<(), String> {
        let sql = "UPDATE comics SET author=?2, author_at=max(?3,author_at+1) WHERE id=?1";
        self.set(sql, params![id, author.trim(), now()])
    }

    /// The user's choice, which counts from now on.
    pub fn set_cover(&self, id: &str, mark: &CoverMark) -> Result<(), String> {
        let mine = self.get(id)?.and_then(|c| c.cover);
        let mut mark = mark.clone();
        mark.at = mark.at.max(mine.map_or(0, |m| m.at) + 1);
        let sql = "UPDATE comics SET cover=?2 WHERE id=?1";
        self.set(sql, params![id, cover_text(Some(&mark))])
    }

    /// Takes a comic off the list. Its file is the caller's.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.db
            .execute("DELETE FROM comics WHERE id=?1", [id])
            .map(drop)
            .map_err(text)
    }

    pub fn corrections(&self, id: &str, page: u32) -> Result<Vec<Correction>, String> {
        self.saved_corrections("WHERE comic=?1 AND page=?2", params![id, page])
    }

    fn saved_corrections(
        &self,
        which: &str,
        values: impl rusqlite::Params,
    ) -> Result<Vec<Correction>, String> {
        let sql = format!("SELECT comic,page,bubble,text,changed FROM corrections {which}");
        let mut query = self.db.prepare(&sql).map_err(text)?;
        let rows = query.query_map(values, |r| {
            Ok(Correction {
                comic: r.get(0)?,
                page: r.get(1)?,
                bubble: r.get(2)?,
                text: r.get(3)?,
                changed: r.get(4)?,
            })
        });
        rows.map_err(text)?.collect::<Result<_, _>>().map_err(text)
    }

    /// `None` goes back to the recognised text.
    pub fn correct(
        &self,
        id: &str,
        page: u32,
        bubble: &str,
        corrected: Option<&str>,
    ) -> Result<(), String> {
        let number = page.to_string();
        let what = [id, &number, bubble];
        let Some(t) = corrected else {
            return self.gone(CORRECTION, &what);
        };
        let at = added_at(&self.db, CORRECTION, &key(&what)).map_err(text)?;
        self.db
            .execute(
                "INSERT OR REPLACE INTO corrections VALUES(?1,?2,?3,?4,?5)",
                params![id, page, bubble, t, at],
            )
            .map(drop)
            .map_err(text)
    }

    fn places(&self, sql: &str) -> Result<Vec<WebPlace>, String> {
        let mut query = self.db.prepare(sql).map_err(text)?;
        let rows = query.query_map([], |r| {
            Ok(WebPlace {
                url: r.get(0)?,
                title: r.get(1)?,
                at: r.get(2)?,
            })
        });
        rows.map_err(text)?.collect::<Result<_, _>>().map_err(text)
    }

    /// Oldest first.
    pub fn bookmarks(&self) -> Result<Vec<WebPlace>, String> {
        self.places("SELECT url,title,added FROM bookmarks ORDER BY added,url")
    }

    /// Adds a page, or takes it away when `title` is `None`.
    pub fn bookmark(&self, url: &str, title: Option<&str>) -> Result<(), String> {
        let Some(title) = title else {
            return self.gone(BOOKMARK, &[url]);
        };
        let at = added_at(&self.db, BOOKMARK, url).map_err(text)?;
        self.db
            .execute(
                "INSERT INTO bookmarks VALUES(?1,?2,?3)
                 ON CONFLICT DO UPDATE SET title=excluded.title",
                params![url, title, at],
            )
            .map(drop)
            .map_err(text)
    }

    /// The last page of each site, last visited first.
    pub fn visited(&self) -> Result<Vec<WebPlace>, String> {
        self.places(
            "SELECT url,title,visited FROM sites WHERE url<>'' ORDER BY visited DESC,site LIMIT 24",
        )
    }

    pub fn visit(&self, url: &str, title: &str) -> Result<(), String> {
        let Some(site) = crate::web::site(url) else {
            return Ok(());
        };
        self.db
            .execute(
                "INSERT INTO sites VALUES(?1,NULL,?2,?3,?4) ON CONFLICT DO UPDATE SET
                 title=CASE WHEN excluded.title='' AND url=excluded.url THEN title
                 ELSE excluded.title END, url=excluded.url, visited=excluded.visited",
                params![site, url, title, now()],
            )
            .map(drop)
            .map_err(text)
    }

    /// The language chosen or found for a site.
    pub fn site_language(&self, url: &str) -> Result<Option<String>, String> {
        let site = crate::web::site(url).unwrap_or_default();
        let sql = "SELECT lang FROM sites WHERE site=?1";
        let found = self.db.query_row(sql, [site], |r| r.get(0)).optional();
        Ok(found.map_err(text)?.flatten())
    }

    pub fn set_site_language(&self, url: &str, lang: &str) -> Result<(), String> {
        let Some(site) = crate::web::site(url) else {
            return Ok(());
        };
        self.db
            .execute(
                "INSERT INTO sites VALUES(?1,?2,'','',0) ON CONFLICT DO UPDATE SET lang=excluded.lang",
                params![site, lang],
            )
            .map(drop)
            .map_err(text)
    }

    /// Forgets what was visited: one site, or all of them. Bookmarks stay.
    pub fn forget_sites(&self, url: Option<&str>) -> Result<(), String> {
        match url.map(|u| crate::web::site(u).unwrap_or_default()) {
            Some(site) => self.db.execute("DELETE FROM sites WHERE site=?1", [site]),
            None => self.db.execute("DELETE FROM sites", []),
        }
        .map(drop)
        .map_err(text)
    }

    /// Comics of one site or all, last read first; those only looked at last.
    pub fn site_comics(&self, site: Option<&str>, limit: u32) -> Result<Vec<SiteComic>, String> {
        let mut query = self
            .db
            .prepare(
                "SELECT * FROM site_comics WHERE ?1 IS NULL OR site=?1
                 ORDER BY opened DESC,site,id LIMIT ?2",
            )
            .map_err(text)?;
        let rows = query.query_map(params![site, limit], |r| {
            Ok(SiteComic {
                site: r.get(0)?,
                id: r.get(1)?,
                title: r.get(2)?,
                cover: r.get(3)?,
                chapters: r.get(4)?,
                opened: r.get(5)?,
            })
        });
        rows.map_err(text)?.collect::<Result<_, _>>().map_err(text)
    }

    pub fn site_comic(&self, site: &str, id: &str) -> Result<Option<SiteComic>, String> {
        let all = self.site_comics(Some(site), u32::MAX)?;
        Ok(all.into_iter().find(|c| c.id == id))
    }

    fn site_chapters_where(&self, sql: &str, a: &str, b: &str) -> Result<Vec<SiteChapter>, String> {
        let sql = format!("SELECT * FROM site_chapters WHERE {sql} ORDER BY opened DESC,id");
        let mut query = self.db.prepare(&sql).map_err(text)?;
        let rows = query.query_map([a, b], site_chapter);
        rows.map_err(text)?.collect::<Result<_, _>>().map_err(text)
    }

    /// Chapters of a comic that were opened, the last one first.
    pub fn site_chapters(&self, site: &str, comic: &str) -> Result<Vec<SiteChapter>, String> {
        self.site_chapters_where("site=?1 AND comic=?2", site, comic)
    }

    /// Remembers a comic's title, cover and number of chapters. When it was
    /// read stays, unless this is later.
    pub fn see_site_comic(&self, comic: &SiteComic) -> Result<(), String> {
        put_site_comic(&self.db, comic).map_err(text)
    }

    /// The place in a chapter. Finished stays finished.
    pub fn read_site_chapter(&self, chapter: &SiteChapter) -> Result<(), String> {
        put_site_chapter(&self.db, chapter).map_err(text)?;
        if chapter.blocked.is_some() {
            return Ok(());
        }
        self.db
            .execute(
                "UPDATE site_comics SET opened=max(opened,?3) WHERE site=?1 AND id=?2",
                params![chapter.site, chapter.comic, chapter.opened],
            )
            .map(drop)
            .map_err(text)
    }

    /// Marks a chapter read or unread.
    pub fn finish_site_chapter(
        &self,
        site: &str,
        comic: &str,
        id: &str,
        yes: bool,
    ) -> Result<(), String> {
        self.db
            .execute(
                "UPDATE site_chapters SET finished=?4, changed=?5,
                 page=CASE WHEN ?4 THEN page ELSE 0 END WHERE site=?1 AND comic=?2 AND id=?3",
                params![site, comic, id, yes, now()],
            )
            .map(drop)
            .map_err(text)
    }

    /// Marks a chapter as read whose address is not known.
    pub fn mark_site_chapter(
        &self,
        site: &str,
        comic: &str,
        number: &str,
        name: &str,
    ) -> Result<(), String> {
        let id = format!("?{number} {name}");
        let changed = added_at(&self.db, SITE_CHAPTER, &key(&[site, comic, &id]));
        let mark = SiteChapter {
            site: site.into(),
            comic: comic.into(),
            id,
            changed: changed.map_err(text)?,
            number: number.into(),
            name: name.into(),
            finished: true,
            ..SiteChapter::default()
        };
        put_site_chapter(&self.db, &mark).map_err(text)
    }

    pub fn unmark_site_chapter(&self, site: &str, comic: &str, id: &str) -> Result<(), String> {
        self.gone(SITE_CHAPTER, &[site, comic, id])
    }

    /// Takes a comic out of the history.
    pub fn forget_site_comic(&self, site: &str, id: &str) -> Result<(), String> {
        self.gone(SITE_COMIC, &[site, id])
    }

    /// Nothing a backup would need.
    pub fn is_empty(&self) -> Result<bool, String> {
        let any = "SELECT EXISTS(SELECT 1 FROM comics WHERE location<>'')
                   OR EXISTS(SELECT 1 FROM bookmarks) OR EXISTS(SELECT 1 FROM site_comics)";
        let any: bool = self.db.query_row(any, [], |r| r.get(0)).map_err(text)?;
        Ok(!any)
    }

    /// Everything here, for a backup.
    pub fn save(&self) -> Result<String, String> {
        let saved = Saved {
            comics: self.list()?,
            corrections: self.saved_corrections("ORDER BY comic,page,bubble", [])?,
            bookmarks: self.bookmarks()?,
            site_comics: self.site_comics(None, u32::MAX)?,
            site_chapters: self.site_chapters_where("1 OR ?1=?2", "", "")?,
            gone: Vec::new(),
        };
        serde_json::to_string(&saved).map_err(|e| e.to_string())
    }

    /// Takes a backup in. Of two versions the one changed last wins, unless
    /// `replace` empties the list first. A comic already here keeps its file.
    pub fn restore(&mut self, saved: &str, replace: bool) -> Result<(), String> {
        let saved: Saved = serde_json::from_str(saved)
            .map_err(|e| format!("The comics in this backup cannot be read ({e})."))?;
        if !saved.comics.iter().all(Comic::is_valid) {
            return Err("The comics in this backup are damaged.".into());
        }
        self.take(saved, true, replace)
    }

    /// What other devices are to know: no files, and nothing that is only
    /// about this device. `None` when there is nothing.
    pub fn sync_out(&self) -> Result<Option<serde_json::Value>, String> {
        let mut comics = self.list()?;
        comics.extend(self.elsewhere()?);
        comics.sort_by(|a, b| a.id.cmp(&b.id));
        for c in &mut comics {
            (c.location, c.copied, c.text) = (String::new(), false, None);
        }
        let mut chapters = self.site_chapters_where("1 OR ?1=?2", "", "")?;
        chapters.retain(|c| c.blocked.is_none());
        let mut query = self
            .db
            .prepare("SELECT kind,what,at FROM gone ORDER BY kind,what")
            .map_err(text)?;
        let gone = query.query_map([], |r| {
            Ok(Gone {
                kind: r.get(0)?,
                what: r.get(1)?,
                at: r.get(2)?,
            })
        });
        let saved = Saved {
            comics,
            corrections: self.saved_corrections("ORDER BY comic,page,bubble", [])?,
            bookmarks: self.bookmarks()?,
            site_comics: self.site_comics(None, u32::MAX)?,
            site_chapters: chapters,
            gone: gone
                .map_err(text)?
                .collect::<Result<_, _>>()
                .map_err(text)?,
        };
        if saved == Saved::default() {
            return Ok(None);
        }
        serde_json::to_value(&saved)
            .map(Some)
            .map_err(|e| e.to_string())
    }

    /// Puts together what [`Self::sync_out`] said on another device and what is
    /// here. `true` when something is new.
    pub fn sync_in(&mut self, theirs: &serde_json::Value) -> Result<bool, String> {
        let mut theirs: Saved = Saved::deserialize(theirs)
            .map_err(|e| format!("The comics of another device cannot be read ({e})."))?;
        theirs.comics.retain(Comic::is_valid);
        for c in &mut theirs.comics {
            (c.location, c.copied, c.text) = (String::new(), false, None);
        }
        let before = self.sync_out()?;
        self.take(theirs, false, false)?;
        Ok(self.sync_out()? != before)
    }

    fn take(&mut self, saved: Saved, backup: bool, replace: bool) -> Result<(), String> {
        let tx = self.db.transaction().map_err(text)?;
        let mut taken = std::collections::HashSet::new();
        (|| -> rusqlite::Result<()> {
            if replace {
                for table in [
                    "comics",
                    "bookmarks",
                    "site_comics",
                    "site_chapters",
                    "gone",
                ] {
                    tx.execute(&format!("DELETE FROM {table}"), [])?;
                }
            }
            for g in &saved.gone {
                take_gone(&tx, g)?;
            }
            // When something counts as added: `None` when it was taken away
            // after that. What a backup has comes back.
            let since = |kind: &str, what: &str, at: i64| -> rusqlite::Result<Option<i64>> {
                Ok(match gone_at(&tx, kind, what)? {
                    Some(gone) if gone >= at => backup.then_some(gone + 1),
                    _ => Some(at),
                })
            };
            for c in saved.site_comics {
                if let Some(opened) = since(SITE_COMIC, &key(&[&c.site, &c.id]), c.opened)? {
                    take_site_comic(&tx, SiteComic { opened, ..c })?;
                }
            }
            for mut c in saved.site_chapters {
                let comic = key(&[&c.site, &c.comic]);
                let Some(at) = since(SITE_COMIC, &comic, c.stamp())? else {
                    continue;
                };
                let chapter = key(&[&c.site, &c.comic, &c.id]);
                let Some(at) = since(SITE_CHAPTER, &chapter, at)? else {
                    continue;
                };
                if at > c.stamp() {
                    c.changed = at;
                }
                take_site_chapter(&tx, &c)?;
            }
            for b in &saved.bookmarks {
                if crate::web::allowed(&b.url)
                    && let Some(at) = since(BOOKMARK, &b.url, b.at)?
                {
                    tx.execute(
                        "INSERT OR IGNORE INTO bookmarks VALUES(?1,?2,?3)",
                        params![b.url, b.title, at],
                    )?;
                }
            }
            for mut c in saved.comics {
                c.finished = match c.finished {
                    Some(at) => since(FINISHED, &c.id, at)?,
                    None => None,
                };
                take_comic(&tx, &c)?;
                taken.insert(c.id);
            }
            for c in &saved.corrections {
                let what = key(&[&c.comic, &c.page.to_string(), &c.bubble]);
                if taken.contains(&c.comic)
                    && let Some(at) = since(CORRECTION, &what, c.changed)?
                {
                    tx.execute(
                        "INSERT INTO corrections VALUES(?1,?2,?3,?4,?5)
                         ON CONFLICT DO UPDATE SET text=excluded.text, changed=excluded.changed
                         WHERE excluded.changed>corrections.changed",
                        params![c.comic, c.page, c.bubble, c.text, at],
                    )?;
                }
            }
            Ok(())
        })()
        .map_err(text)?;
        tx.commit().map_err(text)
    }
}

// What can be taken away on one device and then goes on all.
const BOOKMARK: &str = "bookmark";
const CORRECTION: &str = "correction";
/// The mark that a comic was read to its end.
const FINISHED: &str = "finished";
const SITE_COMIC: &str = "site comic";
const SITE_CHAPTER: &str = "site chapter";

/// A name in the table of what is gone.
fn key(parts: &[&str]) -> String {
    parts.join("\u{1f}")
}

fn gone_at(db: &Connection, kind: &str, what: &str) -> rusqlite::Result<Option<i64>> {
    let sql = "SELECT at FROM gone WHERE kind=?1 AND what=?2";
    db.query_row(sql, [kind, what], |r| r.get(0)).optional()
}

/// Now, and in any case after it was taken away: clocks differ.
fn added_at(db: &Connection, kind: &str, what: &str) -> rusqlite::Result<i64> {
    Ok(now().max(gone_at(db, kind, what)?.map_or(0, |at| at + 1)))
}

/// Takes something away here, and remembers that it was.
fn take_gone(db: &Connection, g: &Gone) -> rusqlite::Result<()> {
    let parts: Vec<&str> = g.what.split('\u{1f}').collect();
    match (g.kind.as_str(), parts.as_slice()) {
        (BOOKMARK, [url]) => {
            let sql = "DELETE FROM bookmarks WHERE url=?1 AND added<=?2";
            db.execute(sql, params![url, g.at])?
        }
        (CORRECTION, [comic, page, bubble]) => db.execute(
            "DELETE FROM corrections
             WHERE comic=?1 AND page=CAST(?2 AS INTEGER) AND bubble=?3 AND changed<=?4",
            params![comic, page, bubble, g.at],
        )?,
        (FINISHED, [id]) => {
            let sql = "UPDATE comics SET finished=NULL WHERE id=?1 AND finished<=?2";
            db.execute(sql, params![id, g.at])?
        }
        (SITE_COMIC, [site, id]) => {
            let sql = "DELETE FROM site_comics WHERE site=?1 AND id=?2 AND opened<=?3";
            db.execute(sql, params![site, id, g.at])?;
            db.execute(
                "DELETE FROM site_chapters
                 WHERE site=?1 AND comic=?2 AND max(opened,changed)<=?3",
                params![site, id, g.at],
            )?
        }
        (SITE_CHAPTER, [site, comic, id]) => db.execute(
            "DELETE FROM site_chapters
             WHERE site=?1 AND comic=?2 AND id=?3 AND max(opened,changed)<=?4",
            params![site, comic, id, g.at],
        )?,
        // From a newer 夜读.
        _ => return Ok(()),
    };
    db.execute(
        "INSERT INTO gone VALUES(?1,?2,?3) ON CONFLICT DO UPDATE SET at=max(at,excluded.at)",
        params![g.kind, g.what, g.at],
    )
    .map(drop)
}

/// The place and the details each come from where they changed last. The file
/// stays the one here.
fn take_comic(db: &Connection, c: &Comic) -> rusqlite::Result<()> {
    let sql = "SELECT * FROM comics WHERE id=?1";
    let Some(mine) = db.query_row(sql, [&c.id], comic).optional()? else {
        return insert(db, c);
    };
    let placed = if c.stamp() > mine.stamp() { c } else { &mine };
    let details = if c.changed > mine.changed { c } else { &mine };
    let author = match c.author_at.cmp(&mine.author_at) {
        Ordering::Greater => c,
        Ordering::Equal if mine.author.is_empty() => c,
        _ => &mine,
    };
    let cover = match &c.cover {
        Some(theirs) if CoverMark::newer(mine.cover.as_ref(), theirs) => Some(theirs),
        _ => mine.cover.as_ref(),
    };
    // Not a REPLACE, which would drop the corrections.
    db.execute(
        "UPDATE comics SET title=?2, series=?3, series_key=?4, volume=?5, lang=?6, rtl=?7,
         mode=?8, shift=?9, changed=?10, page=min(?11,pages-1), offset=?12, opened=?13,
         placed=?14, finished=?15, added=?16, author=?17, author_at=?18, cover=?19 WHERE id=?1",
        params![
            c.id,
            details.title,
            details.series,
            details.series_key,
            numbers(&details.volume),
            details.lang,
            details.right_to_left,
            details.mode.tag(),
            details.shift,
            details.changed,
            placed.page,
            placed.offset,
            placed.opened,
            placed.stamp(),
            mine.finished.max(c.finished),
            mine.added.min(c.added),
            author.author,
            author.author_at,
            cover_text(cover),
        ],
    )
    .map(drop)
}

fn take_site_comic(db: &Connection, mut c: SiteComic) -> rusqlite::Result<()> {
    let sql = "SELECT title<>'' AND cover<>'' FROM site_comics
               WHERE site=?1 AND id=?2 AND opened>=?3";
    let known = db.query_row(sql, params![c.site, c.id, c.opened], |r| r.get(0));
    if known.optional()?.unwrap_or(false) {
        (c.title, c.cover) = Default::default();
    }
    put_site_comic(db, &c)
}

fn take_site_chapter(db: &Connection, c: &SiteChapter) -> rusqlite::Result<()> {
    let mine = db
        .query_row(
            "SELECT * FROM site_chapters WHERE site=?1 AND comic=?2 AND id=?3",
            [&c.site, &c.comic, &c.id],
            site_chapter,
        )
        .optional()?;
    let Some(mine) = mine else {
        return insert_site_chapter(db, c);
    };
    let (new, old) = if c.stamp() > mine.stamp() {
        (c, &mine)
    } else {
        (&mine, c)
    };
    // Only a mark by hand takes "read" away; reading on does not.
    let finished = new.finished || old.finished && new.changed <= old.stamp();
    db.execute(
        "UPDATE site_chapters SET number=?4, name=?5, page=?6, part=?7, pages=?8, finished=?9,
         opened=?10, changed=?11 WHERE site=?1 AND comic=?2 AND id=?3",
        params![
            c.site,
            c.comic,
            c.id,
            new.number,
            new.name,
            new.page,
            new.part,
            new.pages,
            finished,
            new.opened,
            new.changed.max(old.changed)
        ],
    )
    .map(drop)
}

fn insert_site_chapter(db: &Connection, c: &SiteChapter) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO site_chapters VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            c.site, c.comic, c.id, c.number, c.name, c.page, c.part, c.pages, c.finished,
            c.blocked, c.opened, c.changed
        ],
    )
    .map(drop)
}

fn site_chapter(r: &Row) -> rusqlite::Result<SiteChapter> {
    Ok(SiteChapter {
        site: r.get("site")?,
        comic: r.get("comic")?,
        id: r.get("id")?,
        number: r.get("number")?,
        name: r.get("name")?,
        page: r.get("page")?,
        part: r.get("part")?,
        pages: r.get("pages")?,
        finished: r.get("finished")?,
        blocked: r.get("blocked")?,
        opened: r.get("opened")?,
        changed: r.get("changed")?,
    })
}

fn put_site_comic(db: &Connection, c: &SiteComic) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO site_comics VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT DO UPDATE SET
         title=CASE WHEN excluded.title='' THEN title ELSE excluded.title END,
         cover=CASE WHEN excluded.cover='' THEN cover ELSE excluded.cover END,
         chapters=max(chapters,excluded.chapters), opened=max(opened,excluded.opened)",
        params![c.site, c.id, c.title, c.cover, c.chapters, c.opened],
    )
    .map(drop)
}

/// Of two places the later one wins. One that is not offered here now keeps
/// its place.
fn put_site_chapter(db: &Connection, c: &SiteChapter) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO site_chapters VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
         ON CONFLICT DO UPDATE SET number=excluded.number, name=excluded.name,
         page=iif(excluded.blocked IS NULL,excluded.page,page),
         part=iif(excluded.blocked IS NULL,excluded.part,part),
         pages=iif(excluded.blocked IS NULL,excluded.pages,pages),
         finished=max(finished,excluded.finished), blocked=excluded.blocked, opened=excluded.opened,
         changed=max(changed,excluded.changed) WHERE excluded.opened>=opened",
        params![
            c.site, c.comic, c.id, c.number, c.name, c.page, c.part, c.pages, c.finished,
            c.blocked, c.opened, c.changed
        ],
    )
    .map(drop)
}

/// The outer error is SQLite's; the inner one is for the user.
fn connect(path: &Path) -> rusqlite::Result<Result<Connection, String>> {
    let mut db = Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "FULL")?;
    db.pragma_update(None, "foreign_keys", true)?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let version: i32 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version > VERSION {
        return Ok(Err(
            "The list of comics was saved by a newer 夜读. Update this one.".into(),
        ));
    }
    if version == 0 {
        tx.execute_batch(SCHEMA)?;
        tx.pragma_update(None, "user_version", VERSION)?;
    }
    tx.execute_batch(WEB)?;
    const NUMBER: &str = "INTEGER NOT NULL DEFAULT 0";
    const TEXT: &str = "TEXT NOT NULL DEFAULT ''";
    for (table, column, kind) in [
        ("comics", "placed", NUMBER),
        ("site_chapters", "changed", NUMBER),
        ("comics", "author", TEXT),
        ("comics", "author_at", NUMBER),
        ("comics", "cover", TEXT),
    ] {
        let sql = "SELECT count(*) FROM pragma_table_info(?1) WHERE name=?2";
        if tx.query_row(sql, [table, column], |r| r.get::<_, i64>(0))? == 0 {
            tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
        }
    }
    // A damaged table shows only when it is read.
    tx.query_row("SELECT count(title) FROM comics", [], |_| Ok(()))?;
    tx.commit()?;
    Ok(Ok(db))
}

/// A mark as it is kept in the table; empty for none.
fn cover_text(mark: Option<&CoverMark>) -> String {
    mark.and_then(|m| serde_json::to_string(m).ok())
        .unwrap_or_default()
}

fn numbers(volume: &[u32]) -> String {
    volume
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn comic(r: &Row) -> rusqlite::Result<Comic> {
    Ok(Comic {
        id: r.get("id")?,
        title: r.get("title")?,
        series: r.get("series")?,
        series_key: r.get("series_key")?,
        volume: r
            .get::<_, String>("volume")?
            .split(',')
            .filter_map(|n| n.parse().ok())
            .collect(),
        lang: r.get("lang")?,
        right_to_left: r.get("rtl")?,
        mode: Mode::from_tag(&r.get::<_, String>("mode")?),
        shift: r.get("shift")?,
        pages: r.get("pages")?,
        kind: r.get("kind")?,
        location: r.get("location")?,
        copied: r.get("copied")?,
        text: r.get("text")?,
        volume_uuid: r.get("volume_uuid")?,
        added: r.get("added")?,
        opened: r.get("opened")?,
        finished: r.get("finished")?,
        page: r.get("page")?,
        offset: r.get("offset")?,
        placed: r.get("placed")?,
        changed: r.get("changed")?,
        author: r.get("author")?,
        author_at: r.get("author_at")?,
        cover: serde_json::from_str(&r.get::<_, String>("cover")?).ok(),
    })
}

fn insert(db: &Connection, c: &Comic) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO comics(id,title,series,series_key,volume,lang,rtl,mode,shift,pages,kind,
         location,copied,text,volume_uuid,added,opened,finished,page,offset,placed,
         changed,author,author_at,cover) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,
         ?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25)",
        params![
            c.id,
            c.title,
            c.series,
            c.series_key,
            numbers(&c.volume),
            c.lang,
            c.right_to_left,
            c.mode.tag(),
            c.shift,
            c.pages,
            c.kind,
            c.location,
            c.copied,
            c.text,
            c.volume_uuid,
            c.added,
            c.opened,
            c.finished,
            c.page,
            c.offset,
            c.placed,
            c.changed,
            c.author,
            c.author_at,
            cover_text(c.cover.as_ref().filter(|m| m.is_valid()))
        ],
    )
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(id: char, uuid: Option<&str>) -> Comic {
        Comic {
            id: id.to_string().repeat(64),
            title: format!("Comic {id}"),
            volume: vec![20, 5],
            pages: 10,
            kind: "zip".into(),
            location: format!("C:/{id}.cbz"),
            volume_uuid: uuid.map(str::to_owned),
            added: 5,
            changed: 5,
            ..Comic::default()
        }
    }

    #[test]
    fn websites_are_remembered_and_bookmarks_are_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("a.sqlite")).unwrap();
        store
            .set_site_language("https://www.a.example/x", "ja")
            .unwrap();
        assert!(store.visited().unwrap().is_empty());
        store.visit("https://a.example/1", "One").unwrap();
        store.visit("https://a.example/2", "Two").unwrap();
        store.visit("https://a.example/2", "").unwrap();
        store.visit("about:blank", "").unwrap();
        let seen = store.visited().unwrap();
        assert_eq!((seen.len(), seen[0].title.as_str()), (1, "Two"));
        let lang = store.site_language("http://a.example/").unwrap();
        assert_eq!(lang.as_deref(), Some("ja"));
        store.bookmark("https://a.example/1", Some("One")).unwrap();
        store.bookmark("https://b.example/", Some("B")).unwrap();
        store.bookmark("https://b.example/", None).unwrap();
        let comic = SiteComic {
            site: "bilibili".into(),
            id: "7".into(),
            title: "T".into(),
            chapters: 9,
            ..SiteComic::default()
        };
        store.see_site_comic(&comic).unwrap();
        let mut place = SiteChapter {
            site: "bilibili".into(),
            comic: "7".into(),
            id: "70".into(),
            page: 4,
            part: 0.5,
            pages: 8,
            finished: true,
            opened: 5,
            ..SiteChapter::default()
        };
        store.read_site_chapter(&place).unwrap();
        // An older place, and one that is later but not at the end.
        place = SiteChapter {
            page: 1,
            finished: false,
            opened: 4,
            ..place
        };
        store.read_site_chapter(&place).unwrap();
        assert_eq!(store.site_chapters("bilibili", "7").unwrap()[0].page, 4);
        store
            .read_site_chapter(&SiteChapter { opened: 6, ..place })
            .unwrap();
        let read = store.site_chapters("bilibili", "7").unwrap();
        assert_eq!((read[0].page, read[0].finished), (1, true));
        assert_eq!(store.site_comics(None, 9).unwrap()[0].opened, 6);
        let saved = store.save().unwrap();
        assert!(!saved.contains("Two"));
        store.forget_sites(None).unwrap();
        assert_eq!(store.site_language("https://a.example/").unwrap(), None);

        let mut other = Store::open(&dir.path().join("b.sqlite")).unwrap();
        let evil = saved.replace("https://a.example/1", "file:///c:/x");
        other.restore(&evil, false).unwrap();
        assert!(other.bookmarks().unwrap().is_empty());
        other.restore(&saved, true).unwrap();
        assert_eq!(other.bookmarks().unwrap(), store.bookmarks().unwrap());
        assert_eq!(other.site_comics(None, 9), store.site_comics(None, 9));
        assert_eq!(other.site_chapters("bilibili", "7").unwrap(), read);
        store
            .restore(r#"{"comics":[],"corrections":[]}"#, false)
            .unwrap();
        assert_eq!(store.bookmarks().unwrap().len(), 1);
    }

    #[test]
    fn a_comic_keeps_its_place_through_moves_and_smaller_copies() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("comics.sqlite");
        let mut store = Store::open(&path).unwrap();
        let first = a('a', Some("v"));
        assert_eq!(store.add(&first), Ok(Added::New));
        store.set_place(&first.id, 4, 0.5).unwrap();
        store.correct(&first.id, 4, "1,2", Some("对")).unwrap();
        // Moved.
        let moved = Comic {
            location: "D:/a.cbz".into(),
            title: "Other".into(),
            ..first.clone()
        };
        assert_eq!(store.add(&moved), Ok(Added::Known));
        // Other pictures of the same volume.
        assert_eq!(store.add(&a('b', Some("v"))), Ok(Added::Replaced));
        drop(store);

        let mut store = Store::open(&path).unwrap();
        let all = store.list().unwrap();
        assert_eq!(all.len(), 1);
        let c = &all[0];
        assert_eq!(
            (c.page, c.offset, c.volume.as_slice()),
            (4, 0.5, &[20, 5][..])
        );
        assert_eq!(
            (c.title.as_str(), c.location.as_str()),
            ("Comic a", "C:/b.cbz")
        );
        assert_eq!(store.corrections(&c.id, 4).unwrap()[0].text, "对");
        // A comic with as many pages and no such mark is another one.
        assert_eq!(store.add(&a('c', None)), Ok(Added::New));
        store.set_place(&c.id, 99, 0.0).unwrap();
        let c = store.get(&c.id).unwrap().unwrap();
        assert!(c.page == 9 && c.finished.is_some());
        store.set_unread(&c.id).unwrap();
        let c = store.get(&c.id).unwrap().unwrap();
        assert!(c.page == 0 && c.opened.is_none() && c.finished.is_none());
        store.remove(&c.id).unwrap();
        assert!(store.corrections(&c.id, 4).unwrap().is_empty());
        assert!(store.set_place(&c.id, 1, 0.0).is_err());
    }

    #[test]
    fn backups_merge_or_replace() {
        let dir = tempfile::tempdir().unwrap();
        let mut one = Store::open(&dir.path().join("1/comics.sqlite")).unwrap();
        let mut two = Store::open(&dir.path().join("2/comics.sqlite")).unwrap();
        let (a, b) = (a('a', None), a('b', None));
        for c in [&a, &b] {
            one.add(c).unwrap();
        }
        one.set_place(&a.id, 7, 0.0).unwrap();
        one.correct(&a.id, 1, "x", Some("新")).unwrap();
        let elsewhere = Comic {
            location: "/b".into(),
            ..a.clone()
        };
        two.add(&elsewhere).unwrap();
        two.correct(&a.id, 2, "y", Some("留")).unwrap();
        two.restore(&one.save().unwrap(), false).unwrap();
        let mine = two.get(&a.id).unwrap().unwrap();
        assert_eq!((mine.page, mine.location.as_str()), (7, "/b"));
        assert_eq!(two.list().unwrap().len(), 2);
        assert_eq!(two.corrections(&a.id, 1).unwrap().len(), 1);
        assert_eq!(two.corrections(&a.id, 2).unwrap().len(), 1);
        // An older version changes nothing.
        let old = one.save().unwrap();
        two.set_place(&a.id, 2, 0.0).unwrap();
        two.db
            .execute("UPDATE comics SET placed=placed+1000", [])
            .unwrap();
        two.restore(&old, false).unwrap();
        assert_eq!(two.get(&a.id).unwrap().unwrap().page, 2);
        two.restore(&old, true).unwrap();
        assert_eq!(two.save().unwrap(), old);
        assert!(two.restore("{", false).is_err());
        assert!(two.restore(&old.replace(&a.id, "../x"), true).is_err());
        assert_eq!(two.save().unwrap(), old);
    }

    #[test]
    fn devices_share_places_and_what_was_taken_away() {
        let dir = tempfile::tempdir().unwrap();
        let mut one = Store::open(&dir.path().join("1.sqlite")).unwrap();
        let mut two = Store::open(&dir.path().join("2.sqlite")).unwrap();
        assert_eq!(one.sync_out().unwrap(), None);
        let (a, b) = (a('a', None), a('b', None));
        one.add(&a).unwrap();
        one.add(&b).unwrap();
        one.set_place(&a.id, 4, 0.0).unwrap();
        one.correct(&a.id, 1, "x", Some("新")).unwrap();
        one.bookmark("https://a.example/1", Some("One")).unwrap();
        one.see_site_comic(&SiteComic {
            site: "bilibili".into(),
            id: "7".into(),
            title: "T".into(),
            ..SiteComic::default()
        })
        .unwrap();
        one.mark_site_chapter("bilibili", "7", "1", "One").unwrap();
        let read = |id: &str, page, finished, opened| SiteChapter {
            site: "bilibili".into(),
            comic: "7".into(),
            id: id.into(),
            page,
            finished,
            opened,
            ..SiteChapter::default()
        };
        one.read_site_chapter(&read("70", 9, true, 5)).unwrap();
        one.read_site_chapter(&SiteChapter {
            blocked: Some(9),
            ..read("71", 0, false, 9)
        })
        .unwrap();
        // Waits between the syncs, as times are in milliseconds.
        let sync = |from: &Store, to: &mut Store| {
            std::thread::sleep(std::time::Duration::from_millis(3));
            to.sync_in(&from.sync_out().unwrap().unwrap()).unwrap()
        };
        // No path leaves the device, and the comic waits for its file.
        let sent = one.sync_out().unwrap().unwrap().to_string();
        assert!(!sent.contains("C:/") && !sent.contains("\"71\""));
        assert!(sync(&one, &mut two) && !sync(&one, &mut two));
        assert!(two.list().unwrap().is_empty() && !two.is_empty().unwrap());
        assert_eq!(two.elsewhere().unwrap().len(), 2);
        assert_eq!(two.bookmarks().unwrap(), one.bookmarks().unwrap());
        let mine = Comic {
            location: "/a".into(),
            title: "File name".into(),
            changed: 0,
            ..a.clone()
        };
        assert_eq!(two.add(&mine), Ok(Added::New));
        let c = &two.list().unwrap()[0];
        assert_eq!((c.page, c.title.as_str()), (4, "Comic a"));
        assert_eq!(two.corrections(&a.id, 1).unwrap().len(), 1);

        // Read on here, renamed there: both stay.
        two.set_place(&a.id, 9, 0.0).unwrap();
        two.read_site_chapter(&read("70", 2, false, 6)).unwrap();
        one.set_details(&Comic {
            title: "New".into(),
            ..a.clone()
        })
        .unwrap();
        assert!(sync(&two, &mut one) && sync(&one, &mut two));
        for s in [&one, &two] {
            let c = s.get(&a.id).unwrap().unwrap();
            assert_eq!((c.page, c.title.as_str()), (9, "New"));
            assert!(c.finished.is_some());
            let chapter = &s.site_chapters("bilibili", "7").unwrap();
            let chapter = chapter.iter().find(|c| c.id == "70").unwrap();
            assert_eq!((chapter.page, chapter.finished), (2, true));
        }
        assert_eq!(two.get(&a.id).unwrap().unwrap().location, "/a");

        // What is taken away stays away, also when the other sends it.
        two.bookmark("https://a.example/1", None).unwrap();
        two.correct(&a.id, 1, "x", None).unwrap();
        two.set_unread(&a.id).unwrap();
        two.finish_site_chapter("bilibili", "7", "70", false)
            .unwrap();
        two.unmark_site_chapter("bilibili", "7", "?1 One").unwrap();
        sync(&one, &mut two);
        sync(&two, &mut one);
        for s in [&one, &two] {
            assert!(s.bookmarks().unwrap().is_empty());
            assert!(s.corrections(&a.id, 1).unwrap().is_empty());
            let c = s.get(&a.id).unwrap().unwrap();
            assert!(c.page == 0 && c.opened.is_none() && c.finished.is_none());
            let mut chapters = s.site_chapters("bilibili", "7").unwrap();
            chapters.retain(|c| c.blocked.is_none());
            assert!(chapters.len() == 1 && !chapters[0].finished);
        }
        // Until it is added again, or comes back from a backup.
        one.bookmark("https://a.example/1", Some("Again")).unwrap();
        sync(&one, &mut two);
        assert_eq!(two.bookmarks().unwrap()[0].title, "Again");
        let backup = one.save().unwrap();
        one.bookmark("https://a.example/1", None).unwrap();
        one.restore(&backup, false).unwrap();
        sync(&one, &mut two);
        assert_eq!(two.bookmarks().unwrap().len(), 1);

        // Off the list here only: the other device keeps its file.
        two.remove(&a.id).unwrap();
        sync(&two, &mut one);
        assert_eq!(one.list().unwrap().len(), 2);
        sync(&one, &mut two);
        assert!(two.list().unwrap().is_empty());
    }

    #[test]
    fn authors_and_covers_have_times_of_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let mut one = Store::open(&dir.path().join("1.sqlite")).unwrap();
        let mut two = Store::open(&dir.path().join("2.sqlite")).unwrap();
        let a = a('a', None);
        one.add(&a).unwrap();
        one.set_author(&a.id, " 鳥山 明 ").unwrap();
        one.set_cover(&a.id, &CoverMark::title_card(5)).unwrap();
        two.sync_in(&one.sync_out().unwrap().unwrap()).unwrap();
        let get = |s: &Store| s.get(&a.id).unwrap().unwrap();
        assert_eq!(get(&two).author, "鳥山 明");
        assert!(get(&two).cover.unwrap().card);

        // An older version renames the comic and drops what it does not know.
        two.set_details(&Comic {
            title: "New".into(),
            ..get(&two)
        })
        .unwrap();
        two.db
            .execute("UPDATE comics SET changed=changed+1000", [])
            .unwrap();
        let mut sent = two.sync_out().unwrap().unwrap();
        let comic = sent["comics"][0].as_object_mut().unwrap();
        for new in ["author", "author_at", "cover"] {
            comic.remove(new);
        }
        one.sync_in(&sent).unwrap();
        let c = get(&one);
        assert_eq!((c.title.as_str(), c.author.as_str()), ("New", "鳥山 明"));
        assert!(c.cover.unwrap().card);

        // No author, and the own cover again: choices like any other.
        two.set_author(&a.id, "").unwrap();
        two.set_cover(&a.id, &CoverMark::original(1)).unwrap();
        one.sync_in(&two.sync_out().unwrap().unwrap()).unwrap();
        let c = get(&one);
        assert!(c.author.is_empty() && c.cover.unwrap().is_original());
        // The file's author does not come back when it is added again.
        one.add(&Comic {
            author: "File".into(),
            ..a.clone()
        })
        .unwrap();
        assert_eq!(get(&one).author, "");
        let saved = one.save().unwrap();
        two.restore(&saved, true).unwrap();
        assert_eq!(two.save().unwrap(), saved);
    }

    #[test]
    fn a_list_from_before_the_sync_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("comics.sqlite");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.pragma_update(None, "user_version", VERSION).unwrap();
        assert!(!SCHEMA.contains("placed"));
        drop(db);
        let mut store = Store::open(&path).unwrap();
        store.add(&a('a', None)).unwrap();
        assert_eq!(store.list().unwrap()[0].placed, 0);
    }

    #[test]
    fn a_damaged_file_is_kept_and_a_newer_one_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("comics.sqlite");
        std::fs::write(&path, "not a database, but long enough to be looked at").unwrap();
        let store = Store::open(&path).unwrap();
        let kept = store.set_aside.clone().unwrap();
        assert!(
            std::fs::read(dir.path().join(kept))
                .unwrap()
                .starts_with(b"not a")
        );
        assert!(store.list().unwrap().is_empty());
        store
            .db
            .pragma_update(None, "user_version", VERSION + 1)
            .unwrap();
        drop(store);
        assert!(Store::open(&path).err().unwrap().contains("newer"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
