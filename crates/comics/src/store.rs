//! `comics.sqlite`: the comics someone added, where they stopped, how each is
//! shown, and their corrections of recognised text. The files themselves stay
//! where they are.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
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
    pub changed: i64,
}

impl Comic {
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
#[derive(Default, Serialize, Deserialize)]
struct Saved {
    comics: Vec<Comic>,
    corrections: Vec<Correction>,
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
        let mut query = self
            .db
            .prepare("SELECT * FROM comics ORDER BY coalesce(opened,added) DESC, id")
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
                 volume_uuid=coalesce(?6,volume_uuid) WHERE id=?1",
                params![
                    new.id,
                    new.location,
                    new.copied,
                    new.kind,
                    new.text,
                    new.volume_uuid
                ],
            )
            .map_err(text)?;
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
            "UPDATE comics SET page=min(?2,pages-1), offset=?3, opened=?4, changed=?4,
             finished=CASE WHEN ?2>=pages-1 THEN coalesce(finished,?4) ELSE finished END
             WHERE id=?1",
            params![id, page, offset.clamp(0.0, 1.0), now()],
        )
    }

    pub fn set_finished(&self, id: &str, finished: bool) -> Result<(), String> {
        self.set(
            "UPDATE comics SET finished=?2, changed=?3 WHERE id=?1",
            params![id, finished.then(now), now()],
        )
    }

    /// As if it had never been opened.
    pub fn set_unread(&self, id: &str) -> Result<(), String> {
        self.set(
            "UPDATE comics SET page=0, offset=0, opened=NULL, finished=NULL, changed=?2
             WHERE id=?1",
            params![id, now()],
        )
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
        match corrected {
            Some(t) => self.db.execute(
                "INSERT OR REPLACE INTO corrections VALUES(?1,?2,?3,?4,?5)",
                params![id, page, bubble, t, now()],
            ),
            None => self.db.execute(
                "DELETE FROM corrections WHERE comic=?1 AND page=?2 AND bubble=?3",
                params![id, page, bubble],
            ),
        }
        .map(drop)
        .map_err(text)
    }

    /// Everything here, for a backup.
    pub fn save(&self) -> Result<String, String> {
        let saved = Saved {
            comics: self.list()?,
            corrections: self.saved_corrections("ORDER BY comic,page,bubble", [])?,
        };
        serde_json::to_string(&saved).map_err(|e| e.to_string())
    }

    /// Takes a backup in. Of two versions the one changed last wins, unless
    /// `replace` empties the list first. A comic already here keeps its file.
    pub fn restore(&mut self, saved: &str, replace: bool) -> Result<(), String> {
        let saved: Saved = serde_json::from_str(saved)
            .map_err(|e| format!("The comics in this backup cannot be read ({e})."))?;
        let valid = |id: &str| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit());
        if !saved.comics.iter().all(|c| valid(&c.id) && c.pages > 0) {
            return Err("The comics in this backup are damaged.".into());
        }
        let tx = self.db.transaction().map_err(text)?;
        let mut taken = std::collections::HashSet::new();
        (|| -> rusqlite::Result<()> {
            if replace {
                tx.execute("DELETE FROM comics", [])?;
            }
            for c in &saved.comics {
                let mine = tx
                    .query_row("SELECT * FROM comics WHERE id=?1", [&c.id], comic)
                    .optional()?;
                match mine {
                    None => insert(&tx, c)?,
                    Some(mine) if c.changed > mine.changed => {
                        let merged = Comic {
                            location: mine.location,
                            copied: mine.copied,
                            kind: mine.kind,
                            text: mine.text,
                            added: mine.added.min(c.added),
                            ..c.clone()
                        };
                        // Not a REPLACE, which would drop the corrections.
                        tx.execute(
                            "UPDATE comics SET title=?2, series=?3, series_key=?4, volume=?5,
                             lang=?6, rtl=?7, mode=?8, shift=?9, added=?10, opened=?11,
                             finished=?12, page=?13, offset=?14, changed=?15 WHERE id=?1",
                            params![
                                merged.id,
                                merged.title,
                                merged.series,
                                merged.series_key,
                                numbers(&merged.volume),
                                merged.lang,
                                merged.right_to_left,
                                merged.mode.tag(),
                                merged.shift,
                                merged.added,
                                merged.opened,
                                merged.finished,
                                merged.page,
                                merged.offset,
                                merged.changed
                            ],
                        )?;
                    }
                    Some(_) => {}
                }
                taken.insert(c.id.as_str());
            }
            for c in &saved.corrections {
                if taken.contains(c.comic.as_str()) {
                    tx.execute(
                        "INSERT INTO corrections VALUES(?1,?2,?3,?4,?5)
                         ON CONFLICT DO UPDATE SET text=excluded.text, changed=excluded.changed
                         WHERE excluded.changed>corrections.changed",
                        params![c.comic, c.page, c.bubble, c.text, c.changed],
                    )?;
                }
            }
            Ok(())
        })()
        .map_err(text)?;
        tx.commit().map_err(text)
    }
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
    // A damaged table shows only when it is read.
    tx.query_row("SELECT count(title) FROM comics", [], |_| Ok(()))?;
    tx.commit()?;
    Ok(Ok(db))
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
        changed: r.get("changed")?,
    })
}

fn insert(db: &Connection, c: &Comic) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO comics(id,title,series,series_key,volume,lang,rtl,mode,shift,pages,kind,
         location,copied,text,volume_uuid,added,opened,finished,page,offset,changed)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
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
            c.changed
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
            .execute("UPDATE comics SET changed=changed+1000", [])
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
