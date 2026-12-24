//! What Home offers to go on with: comics from files and from Bilibili
//! together, the last one first.

use crate::bilibili;
use crate::cards;
use crate::store::{Comic, Store};

#[derive(Clone, Debug, PartialEq)]
pub enum From {
    File(Box<Comic>),
    Bilibili(Box<bilibili::Going>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Going {
    /// When it was read last.
    pub at: i64,
    pub title: String,
    /// `File · Volume 2 · 40%` or `Bilibili · Ch. 12 · 60%`.
    pub note: String,
    /// 0 to 1; on a website of the chapter.
    pub progress: f32,
    pub from: From,
}

pub fn going(store: &Store, most: usize) -> Result<Vec<Going>, String> {
    let comics = store.list()?;
    let mut all: Vec<Going> = cards::continue_reading(&comics, most)
        .into_iter()
        .map(|i| {
            let c = &comics[i];
            let progress = cards::progress(c);
            let volume = c.volume_name();
            // The volume after one that was finished has not been opened yet.
            let same = comics.iter().filter(|o| {
                o.id == c.id || !c.series_key.is_empty() && o.series_key == c.series_key
            });
            Going {
                at: same.filter_map(|o| o.opened).max().unwrap_or(c.added),
                title: match &volume {
                    Some(_) if !c.series.is_empty() => c.series.clone(),
                    _ => c.title.clone(),
                },
                note: ["File".to_owned()]
                    .into_iter()
                    .chain(volume)
                    .chain([format!("{:.0}%", progress * 100.0)])
                    .collect::<Vec<_>>()
                    .join(" · "),
                progress,
                from: From::File(Box::new(c.clone())),
            }
        })
        .collect();
    for g in bilibili::going(store, most as u32)? {
        let pages = g.chapter.pages.max(1) as f32;
        all.push(Going {
            at: g.comic.opened,
            title: g.comic.title.clone(),
            note: format!("Bilibili · {}", g.note()),
            progress: match g.chapter.finished {
                true => 1.0,
                false => (g.chapter.page as f32 / pages).min(1.0),
            },
            from: From::Bilibili(Box::new(g)),
        });
    }
    all.sort_by_key(|g| std::cmp::Reverse(g.at));
    all.truncate(most);
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{SiteChapter, SiteComic};

    #[test]
    fn files_and_bilibili_are_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("c.sqlite")).unwrap();
        let file = |n: u32, opened| Comic {
            id: n.to_string().repeat(64),
            title: format!("名 {n}"),
            series: "名".into(),
            series_key: "名".into(),
            volume: vec![n * 10],
            pages: 10,
            location: format!("{n}.cbz"),
            page: 9,
            opened,
            finished: opened,
            ..Comic::default()
        };
        store.add(&file(1, Some(50))).unwrap();
        store
            .add(&Comic {
                page: 0,
                ..file(2, None)
            })
            .unwrap();
        let site = SiteComic {
            site: bilibili::SITE.into(),
            id: "7".into(),
            title: "网".into(),
            opened: 40,
            ..SiteComic::default()
        };
        store.see_site_comic(&site).unwrap();
        let chapter = SiteChapter {
            site: bilibili::SITE.into(),
            comic: "7".into(),
            id: "70".into(),
            number: "12".into(),
            page: 6,
            pages: 10,
            opened: 40,
            ..SiteChapter::default()
        };
        store.read_site_chapter(&chapter).unwrap();
        let all = going(&store, 8).unwrap();
        let told: Vec<_> = all.iter().map(|g| (g.at, g.note.as_str())).collect();
        assert_eq!(told[0], (50, "File · Volume 2 · 0%"));
        assert!(told[1].1.starts_with("Bilibili · ") && told[1].1.ends_with(" · 60%"));
        assert_eq!((all.len(), all[0].title.as_str()), (2, "名"));
        assert_eq!(going(&store, 1).unwrap().len(), 1);
    }
}
