//! The text of a page as the reader shows it: from Mokuro, the cache or an
//! engine, with the user's corrections.

use crate::bubbles::{Bubble, Direction, KoreanSpace, bubbles};
use crate::mokuro::Volume;
use crate::store::{Correction, now};
use crate::text::{Line, Rect};
use crate::web::PictureText;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use hanstat_reading_core::lang::Lang;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::path::Path;

/// How far a bubble may have moved, in thousandths of the page, when another
/// engine finds it again.
const MOVED: i64 = 30;

/// Names a page's picture, wherever it comes from.
pub fn picture_hash(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(32);
    for byte in &Sha256::digest(bytes)[..16] {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// What engines read before, in the cache folder: nothing here is the
/// user's own, and there are no pictures.
pub struct TextCache {
    db: Connection,
    limit: u64,
}

impl TextCache {
    /// Begins a new file when this one is damaged.
    pub fn open(path: &Path, limit: u64) -> Result<Self, String> {
        let open = || -> rusqlite::Result<Connection> {
            let db = Connection::open(path)?;
            db.busy_timeout(std::time::Duration::from_secs(5))?;
            db.execute_batch(
                "PRAGMA journal_mode=WAL; PRAGMA synchronous=OFF;
                 CREATE TABLE IF NOT EXISTS kept(
                  name TEXT PRIMARY KEY, value BLOB NOT NULL, used INTEGER NOT NULL
                 ) STRICT, WITHOUT ROWID;
                 CREATE INDEX IF NOT EXISTS by_use ON kept(used);",
            )?;
            Ok(db)
        };
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        let db = open().or_else(|_| {
            for end in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{end}", path.display()));
            }
            open()
        });
        db.map(|db| Self { db, limit }).map_err(|e| e.to_string())
    }

    fn get<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let value: Vec<u8> = self
            .db
            .query_row("SELECT value FROM kept WHERE name=?1", [name], |r| r.get(0))
            .optional()
            .ok()??;
        let _ = self.db.execute(
            "UPDATE kept SET used=?2 WHERE name=?1 AND used<?2-86400000",
            params![name, now()],
        );
        serde_json::from_reader(ZlibDecoder::new(value.as_slice())).ok()
    }

    /// A full disk only means that a page is read again.
    fn put(&self, name: &str, value: &impl Serialize) {
        let mut packed = ZlibEncoder::new(Vec::new(), Compression::fast());
        if serde_json::to_writer(&mut packed, value).is_ok()
            && let Ok(bytes) = packed.finish()
        {
            let _ = self.db.execute(
                "INSERT OR REPLACE INTO kept VALUES(?1,?2,?3)",
                params![name, bytes, now()],
            );
        }
    }

    /// The sizes of a comic's pages, as far as they were known.
    pub fn sizes(&self, comic: &str) -> Vec<Option<(u32, u32)>> {
        self.get(&format!("sizes|{comic}")).unwrap_or_default()
    }

    /// A picture's panels, from [`crate::panels::frames`].
    pub fn frames(&self, picture: &str) -> Option<Vec<Rect>> {
        self.get(&format!("frames|{picture}"))
    }

    pub fn keep_frames(&self, picture: &str, frames: &[Rect]) {
        self.put(&format!("frames|{picture}"), &frames);
    }

    pub fn keep_sizes(&self, comic: &str, sizes: &[Option<(u32, u32)>]) {
        self.put(&format!("sizes|{comic}"), &sizes);
    }

    /// What was read in a website's picture on an earlier visit.
    pub fn web_text(&self, site: &str, picture: &str, read_by: &str) -> Option<PictureText> {
        self.get(&web_name(site, picture, read_by))
    }

    pub fn keep_web_text(&self, site: &str, picture: &str, read_by: &str, text: &PictureText) {
        self.put(&web_name(site, picture, read_by), text);
    }

    /// Forgets the text of one website, or of all.
    pub fn forget_web(&self, site: Option<&str>) {
        let from = site.map_or("web|".to_owned(), |s| format!("web|{s}|"));
        let _ = self.db.execute(
            "DELETE FROM kept WHERE substr(name,1,length(?1))=?1",
            [from],
        );
    }

    /// Forgets what was not used for longest once this holds too much.
    pub fn trim(&self) {
        let held = |sql: &str| self.db.query_row(sql, [], |r| r.get::<_, i64>(0));
        let total = held("SELECT coalesce(sum(length(value)),0) FROM kept").unwrap_or(0);
        if total as u64 <= self.limit {
            return;
        }
        let _ = self.db.execute(
            "DELETE FROM kept WHERE name IN (SELECT name FROM
              (SELECT name, sum(length(value)) OVER (ORDER BY used DESC, name) AS size FROM kept)
              WHERE size>?1)",
            [(self.limit / 4 * 3) as i64],
        );
        let _ = self.db.execute_batch("VACUUM");
    }
}

/// `read_by` is the engine and language.
fn web_name(site: &str, picture: &str, read_by: &str) -> String {
    format!("web|{site}|{}|{read_by}", picture_hash(picture.as_bytes()))
}

/// A page to be read.
pub struct Wanted<'a> {
    /// From [`picture_hash`].
    pub hash: &'a str,
    pub size: (u32, u32),
    /// Engine and model version.
    pub engine: &'a str,
    pub lang: Lang,
    pub direction: Direction,
    /// Mokuro's text and the page's number in it.
    pub given: Option<(&'a Volume, usize)>,
    pub korean_space: KoreanSpace<'a>,
    /// Those of this page.
    pub corrections: &'a [Correction],
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageBubble {
    pub bubble: Bubble,
    /// What a correction is saved under.
    pub key: String,
    pub corrected: bool,
}

/// The bubbles of a page in reading order. `panels` and `read` are asked only
/// for what is neither given nor kept.
pub fn page_text<E>(
    cache: Option<&TextCache>,
    page: &Wanted,
    panels: &mut dyn FnMut() -> Result<Vec<Rect>, E>,
    read: &mut dyn FnMut() -> Result<Vec<Line>, E>,
) -> Result<Vec<PageBubble>, E> {
    let way = match page.direction {
        Direction::LeftToRight => "ltr",
        Direction::RightToLeft => "rtl",
    };
    let name = format!("panels|{}|{way}", page.hash);
    let panels: Vec<Rect> = match cache.and_then(|c| c.get(&name)) {
        Some(kept) => kept,
        None => {
            let found = panels()?;
            if let Some(cache) = cache {
                cache.put(&name, &found);
            }
            found
        }
    };
    let given = page.given.and_then(|(volume, number)| {
        volume.bubbles(
            number,
            page.size,
            page.lang,
            page.direction,
            &panels,
            page.korean_space,
        )
    });
    let found = if let Some(given) = given {
        given
    } else {
        let name = format!("text|{}|{}|{}", page.hash, page.engine, page.lang.tag());
        let lines: Vec<Line> = match cache.and_then(|c| c.get(&name)) {
            Some(kept) => kept,
            None => {
                let lines = read()?;
                if let Some(cache) = cache {
                    cache.put(&name, &lines);
                }
                lines
            }
        };
        bubbles(
            &lines,
            page.lang,
            page.direction,
            &panels,
            page.korean_space,
        )
    };
    Ok(corrected(found, page.size, page.corrections))
}

/// Where a bubble's middle is, in thousandths of the page.
fn middle(rect: &Rect, (width, height): (u32, u32)) -> (i64, i64) {
    let part = |a: f32, b: f32, whole: u32| {
        (f64::from(a + b) / 2.0 / f64::from(whole.max(1)) * 1000.0).round() as i64
    };
    (
        part(rect.x0, rect.x1, width),
        part(rect.y0, rect.y1, height),
    )
}

fn corrected(found: Vec<Bubble>, size: (u32, u32), corrections: &[Correction]) -> Vec<PageBubble> {
    let mut out: Vec<PageBubble> = found
        .into_iter()
        .map(|bubble| {
            let (x, y) = middle(&bubble.rect, size);
            PageBubble {
                bubble,
                key: format!("{x},{y}"),
                corrected: false,
            }
        })
        .collect();
    let place = |key: &str| {
        let (x, y) = key.split_once(',')?;
        Some((x.parse::<i64>().ok()?, y.parse::<i64>().ok()?))
    };
    for c in corrections {
        let Some((x, y)) = place(&c.bubble) else {
            continue;
        };
        let nearest = out
            .iter_mut()
            .filter(|b| !b.corrected)
            .filter_map(|b| {
                let (bx, by) = place(&b.key)?;
                let away = (bx - x).abs().max((by - y).abs());
                (away <= MOVED).then_some((away, b))
            })
            .min_by_key(|(away, _)| *away);
        if let Some((_, b)) = nearest {
            b.bubble = b.bubble.with_text(&c.text);
            b.key.clone_from(&c.bubble);
            b.corrected = true;
        }
    }
    out
}

/// The language a comic's text is in, for one nobody has told us. `None`
/// while there is too little.
pub fn language<'a>(texts: impl IntoIterator<Item = &'a str>) -> Option<Lang> {
    let (mut han, mut kana, mut hangul) = (0, 0, 0);
    for c in texts.into_iter().flat_map(str::chars) {
        match c {
            '\u{3041}'..='\u{30ff}' => kana += 1,
            '\u{ac00}'..='\u{d7a3}' => hangul += 1,
            '\u{3400}'..='\u{9fff}' => han += 1,
            _ => {}
        }
    }
    let all: usize = han + kana + hangul;
    if all < 12 {
        None
    } else if hangul * 2 > all {
        Some(Lang::Ko)
    } else if kana * 8 > all {
        Some(Lang::Ja)
    } else {
        Some(Lang::Zh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bubbles::korean_space_always;
    use crate::text::CharBox;

    fn line(text: &str, x: f32, y: f32) -> Line {
        let mut chars = Vec::new();
        for (i, (at, c)) in text.char_indices().enumerate() {
            let left = x + i as f32 * 20.0;
            chars.push(CharBox {
                start: at as u32,
                end: (at + c.len_utf8()) as u32,
                rect: Rect::new(left, y, left + 20.0, y + 20.0),
            });
        }
        Line {
            text: text.into(),
            rect: Rect::new(x, y, x + chars.len() as f32 * 20.0, y + 20.0),
            vertical: false,
            score: 0.9,
            chars,
        }
    }

    fn correction(bubble: &str, text: &str) -> Correction {
        Correction {
            comic: "c".into(),
            page: 0,
            bubble: bubble.into(),
            text: text.into(),
            changed: 1,
        }
    }

    #[test]
    fn a_page_is_read_once_and_keeps_its_corrections() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("comics/ocr.sqlite");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"not a database, and longer than its header is").unwrap();
        let cache = TextCache::open(&path, 1 << 20).unwrap();
        let mut reads = 0;
        let mut read = |corrections: &[Correction], direction| {
            let wanted = Wanted {
                hash: "h",
                size: (1000, 1000),
                engine: "e",
                lang: Lang::Zh,
                direction,
                given: None,
                korean_space: &korean_space_always,
                corrections,
            };
            let lines = [line("你好世界", 100.0, 100.0), line("再见", 600.0, 100.0)];
            page_text::<()>(Some(&cache), &wanted, &mut || Ok(Vec::new()), &mut || {
                reads += 1;
                Ok(lines.to_vec())
            })
            .unwrap()
        };
        let text = |page: &[PageBubble]| -> Vec<String> {
            page.iter().map(|b| b.bubble.text.clone()).collect()
        };
        let first = read(&[], Direction::LeftToRight);
        assert_eq!(text(&first), ["你好世界", "再见"]);
        assert_eq!(first[0].key, "140,110");
        // Another engine saw it a little lower; the last one belongs nowhere.
        let fixes = [
            correction("145,120", "您好世界"),
            correction("500,900", "x"),
        ];
        let fixed = read(&fixes, Direction::RightToLeft);
        assert_eq!(text(&fixed), ["再见", "您好世界"]);
        assert!(fixed[1].corrected && !fixed[0].corrected);
        assert_eq!(fixed[1].key, "145,120");
        assert_eq!(reads, 1);
    }

    #[test]
    fn the_oldest_is_forgotten_first() {
        let dir = tempfile::tempdir().unwrap();
        let cache = TextCache::open(&dir.path().join("t.sqlite"), 100).unwrap();
        cache.keep_sizes("old", &[Some((1, 2)), None]);
        assert_eq!(cache.sizes("old"), [Some((1, 2)), None]);
        cache.db.execute("UPDATE kept SET used=1", []).unwrap();
        for i in 0..6u32 {
            cache.keep_sizes(&format!("new{i}"), &[Some((i * 7919, i * 104_729))]);
        }
        cache.trim();
        assert_eq!(cache.sizes("old"), []);
        assert!((0..6).any(|i| !cache.sizes(&format!("new{i}")).is_empty()));
    }

    #[test]
    fn kana_tell_japanese_from_chinese() {
        assert_eq!(language(["今日は学校へ行きますか"]), None);
        assert_eq!(language(["今日は学校へ行きますか", "はい"]), Some(Lang::Ja));
        assert_eq!(language(["今天你要去学校吗？我们一起去吧"]), Some(Lang::Zh));
        assert_eq!(
            language(["오늘은 학교에 갑니까? 네, 갑니다"]),
            Some(Lang::Ko)
        );
    }
}
