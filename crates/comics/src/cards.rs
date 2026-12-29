//! What the shelf shows: one card for a comic or a series, what to go on
//! reading, and how far it is read (docs/comics-plan.md §4.2).

use crate::order::natural;
use crate::store::Comic;
use hanstat_reading_core::series;
use std::cmp::Ordering;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// Last read or added first.
    #[default]
    Recent,
    Title,
    /// Last added first.
    Added,
}

impl Sort {
    pub const ALL: [Self; 3] = [Self::Recent, Self::Title, Self::Added];

    pub fn tag(self) -> &'static str {
        match self {
            Self::Recent => "recent",
            Self::Title => "title",
            Self::Added => "added",
        }
    }

    pub fn from_tag(tag: &str) -> Self {
        let known = Self::ALL.into_iter().find(|s| s.tag() == tag);
        known.unwrap_or_default()
    }
}

/// A comic, or the volumes of a series.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// The series' key, or the comic's id.
    pub key: String,
    pub title: String,
    /// "5 volumes", "Volume 1", "Finished"…
    pub note: String,
    /// Indexes of the comics in the list, in reading order.
    pub comics: Vec<usize>,
    /// The one to read now, one of `comics`. Its cover is the card's.
    pub next: usize,
    pub progress: f32,
}

impl Card {
    pub fn is_series(&self) -> bool {
        self.comics.len() > 1
    }
}

/// Begun and not at its end, or begun once more after that.
pub fn is_being_read(c: &Comic) -> bool {
    let again = c.finished.is_none_or(|f| c.opened > Some(f));
    c.opened.is_some() && again && c.page + 1 < c.pages
}

/// 0 to 1.
pub fn progress(c: &Comic) -> f32 {
    if is_being_read(c) {
        (c.page + 1) as f32 / c.pages.max(1) as f32
    } else if c.finished.is_some() || c.opened.is_some() {
        1.0
    } else {
        0.0
    }
}

/// "Page 41 of 188", "Finished" or "Not started".
pub fn place(c: &Comic) -> String {
    if is_being_read(c) {
        format!("Page {} of {}", c.page + 1, c.pages)
    } else if progress(c) > 0.0 {
        "Finished".into()
    } else {
        "Not started".into()
    }
}

fn note(c: &Comic) -> String {
    match c.volume_name() {
        Some(volume) => volume,
        None if is_being_read(c) => pages(c.pages),
        None => place(c),
    }
}

pub fn pages(n: u32) -> String {
    match n {
        1 => "1 page".into(),
        n => format!("{n} pages"),
    }
}

fn touched(c: &Comic) -> i64 {
    c.opened.unwrap_or(c.added)
}

/// Indexes of the comics of each series, volume by volume; every other comic
/// alone. In the order of the list.
fn groups(comics: &[Comic]) -> Vec<Vec<usize>> {
    let mut by_key: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, c) in comics.iter().enumerate() {
        if !c.series_key.is_empty() {
            by_key.entry(&c.series_key).or_default().push(i);
        }
    }
    by_key.retain(|_, of| of.len() > 1 && of.iter().any(|&i| !comics[i].volume.is_empty()));
    let mut groups = Vec::new();
    for (i, c) in comics.iter().enumerate() {
        match by_key.get_mut(c.series_key.as_str()) {
            None => groups.push(vec![i]),
            Some(of) if !of.is_empty() => {
                let mut of = std::mem::take(of);
                of.sort_by(|&a, &b| volume_order(&comics[a], &comics[b]));
                groups.push(of);
            }
            // Its series is there already.
            Some(_) => {}
        }
    }
    groups
}

/// One without a number is the first volume, as in the Library.
fn volume_order(a: &Comic, b: &Comic) -> Ordering {
    let number = |c: &Comic| match c.volume.as_slice() {
        [] => vec![series::UNNUMBERED],
        v => v.to_vec(),
    };
    number(a)
        .cmp(&number(b))
        .then_with(|| natural(&a.title, &b.title))
}

/// The volume to read: the last one opened, or after its end the one that
/// follows, or the first that is not finished.
fn next(comics: &[Comic], of: &[usize]) -> usize {
    let last = (0..of.len())
        .filter(|&n| comics[of[n]].opened.is_some())
        .max_by_key(|&n| comics[of[n]].opened);
    let unread = |from: usize| of[from..].iter().find(|&&i| progress(&comics[i]) < 1.0);
    let after = match last {
        Some(n) if is_being_read(&comics[of[n]]) => return of[n],
        Some(n) => unread(n),
        None => None,
    };
    *after.or_else(|| unread(0)).unwrap_or(&of[0])
}

fn card(comics: &[Comic], of: Vec<usize>) -> Card {
    let next = next(comics, &of);
    let c = &comics[next];
    let (key, title, note) = if of.len() > 1 {
        // Volumes may write the name differently.
        let title = comics[of[0]].series.clone();
        let title = Some(title).filter(|t| !t.is_empty());
        let title = title.unwrap_or_else(|| comics[of[0]].title.clone());
        let done = of.iter().all(|&i| progress(&comics[i]) >= 1.0);
        let note = match done {
            true => format!("{} volumes · finished", of.len()),
            false => format!("{} volumes", of.len()),
        };
        (c.series_key.clone(), title, note)
    } else {
        // "Volume 2" is told below it.
        let title = match c.volume_name() {
            Some(_) if !c.series.is_empty() => c.series.clone(),
            _ => c.title.clone(),
        };
        (c.id.clone(), title, note(c))
    };
    let pages: f32 = of.iter().map(|&i| comics[i].pages as f32).sum();
    let read: f32 = of
        .iter()
        .map(|&i| comics[i].pages as f32 * progress(&comics[i]))
        .sum();
    Card {
        key,
        title,
        note,
        next,
        progress: read / pages.max(1.0),
        comics: of,
    }
}

/// The shelf's cards. All words of `find` must be in a comic's title,
/// author or series; `lang` leaves only comics in that language.
pub fn cards(comics: &[Comic], find: &str, lang: Option<&str>, sort: Sort) -> Vec<Card> {
    let find = find.to_lowercase();
    let words: Vec<&str> = find.split_whitespace().collect();
    let found = |c: &Comic| {
        let text = format!("{}\n{}\n{}", c.title, c.author, c.series).to_lowercase();
        lang.is_none_or(|l| c.lang.as_deref() == Some(l)) && words.iter().all(|w| text.contains(w))
    };
    let mut cards: Vec<Card> = groups(comics)
        .into_iter()
        .filter(|of| of.iter().any(|&i| found(&comics[i])))
        .map(|of| card(comics, of))
        .collect();
    let latest = |card: &Card, of: fn(&Comic) -> i64| {
        let times = card.comics.iter().map(|&i| of(&comics[i]));
        std::cmp::Reverse(times.max().unwrap_or(0))
    };
    match sort {
        Sort::Recent => cards.sort_by_key(|c| latest(c, touched)),
        Sort::Added => cards.sort_by_key(|c| latest(c, |c| c.added)),
        Sort::Title => cards.sort_by(|a, b| natural(&a.title, &b.title)),
    }
    cards
}

/// What to go on reading, the last one first: comics not at their end, and
/// the volume after one that is. Indexes into `comics`.
pub fn continue_reading(comics: &[Comic], most: usize) -> Vec<usize> {
    let mut going: Vec<(i64, usize)> = groups(comics)
        .into_iter()
        .filter_map(|of| {
            let read = of.iter().filter_map(|&i| comics[i].opened).max()?;
            let next = next(comics, &of);
            (progress(&comics[next]) < 1.0 || is_being_read(&comics[next])).then_some((read, next))
        })
        .collect();
    going.sort_by_key(|&(read, _)| std::cmp::Reverse(read));
    going.truncate(most);
    going.into_iter().map(|(_, i)| i).collect()
}

/// Languages the comics are in, the most frequent first.
pub fn languages(comics: &[Comic]) -> Vec<String> {
    let mut count: Vec<(String, usize)> = Vec::new();
    for lang in comics.iter().filter_map(|c| c.lang.as_ref()) {
        match count.iter_mut().find(|(l, _)| l == lang) {
            Some((_, n)) => *n += 1,
            None => count.push((lang.clone(), 1)),
        }
    }
    count.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    count.into_iter().map(|(l, _)| l).collect()
}

/// Gives a comic the names the user typed. `volume` is a number, empty for
/// none; the label it was shown with stays as it is.
pub fn rename(c: &mut Comic, title: &str, series: &str, volume: &str) -> Result<(), String> {
    let (title, name, volume) = (title.trim(), series.trim(), volume.trim());
    if title.is_empty() {
        return Err("Enter a title.".into());
    }
    if volume != series::volume_label(&c.volume) {
        c.volume = if volume.is_empty() {
            Vec::new()
        } else {
            let number = volume.replace(',', ".").parse::<f64>().ok();
            let number = number.filter(|n| (0.0..100_000.0).contains(n));
            let number = number.ok_or("Enter the volume as a number, such as 2 or 2.5.")?;
            vec![(number * 10.0).round() as u32]
        };
    }
    if !c.volume.is_empty() && name.is_empty() {
        return Err("Enter the series this volume belongs to.".into());
    }
    if name != c.series {
        c.series = if name.is_empty() { title } else { name }.to_owned();
        let meta = series::Meta {
            name: c.series.clone(),
            index: 1.0,
        };
        c.series_key = series::of(&c.series, Some(&meta)).key;
    }
    c.title = title.to_owned();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comic(title: &str, volume: &[u32], added: i64) -> Comic {
        Comic {
            id: format!("{title}{volume:?}"),
            title: match volume {
                [] => title.into(),
                _ => format!("{title} {volume:?}"),
            },
            series: title.into(),
            series_key: title.to_lowercase(),
            volume: volume.to_vec(),
            pages: 100,
            added,
            ..Comic::default()
        }
    }

    fn read(c: &mut Comic, page: u32, at: i64) {
        (c.page, c.opened) = (page, Some(at));
        if page + 1 >= c.pages {
            c.finished = c.finished.or(Some(at));
        }
    }

    #[test]
    fn volumes_stack_and_the_next_one_is_offered() {
        let mut all = vec![
            comic("Cats", &[100], 1),
            comic("Moon", &[], 9),
            comic("Cats", &[10], 2),
            comic("Cats", &[20], 3),
            comic("Solo", &[30], 4),
        ];
        let shelf = |all: &[Comic]| cards(all, "", None, Sort::Recent);
        let now = shelf(&all);
        let titles: Vec<&str> = now.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Moon", "Solo", "Cats"]);
        assert_eq!(
            (now[0].note.as_str(), now[0].progress),
            ("Not started", 0.0)
        );
        assert_eq!(now[1].note, "Volume 3");
        assert_eq!((now[2].comics.as_slice(), now[2].next), (&[2, 3, 0][..], 2));
        assert!(continue_reading(&all, 4).is_empty());

        read(&mut all[2], 40, 20);
        read(&mut all[1], 9, 10);
        assert_eq!(continue_reading(&all, 4), [2, 1]);
        assert_eq!(place(&all[2]), "Page 41 of 100");
        assert_eq!(shelf(&all)[1].note, "100 pages");
        // At its end the next volume follows, after the last one nothing.
        read(&mut all[2], 99, 30);
        assert_eq!(continue_reading(&all, 1), [3]);
        assert!((shelf(&all)[0].progress - 1.0 / 3.0).abs() < 1e-4);
        read(&mut all[3], 99, 31);
        read(&mut all[0], 99, 32);
        assert_eq!(continue_reading(&all, 4), [1]);
        assert_eq!(shelf(&all)[0].note, "3 volumes · finished");
        // Read once more.
        read(&mut all[2], 3, 40);
        assert_eq!(continue_reading(&all, 4), [2, 1]);
        assert_eq!(place(&all[2]), "Page 4 of 100");
    }

    #[test]
    fn the_shelf_is_searched_filtered_and_sorted() {
        let mut all = vec![
            comic("Volume 10 of B", &[], 1),
            comic("volume 2 of b", &[], 3),
            comic("猫巷夜话", &[10], 2),
            comic("猫巷夜话", &[20], 0),
        ];
        all[2].lang = Some("zh".into());
        all[3].lang = Some("zh".into());
        all[0].lang = Some("en".into());
        let show = |find: &str, lang, sort| -> Vec<usize> {
            let cards = cards(&all, find, lang, sort);
            cards.into_iter().map(|c| c.comics[0]).collect()
        };
        assert_eq!(show("", None, Sort::Added), [1, 2, 0]);
        assert_eq!(show("", None, Sort::Title), [1, 0, 2]);
        assert_eq!(show("b VOLUME", None, Sort::Title), [1, 0]);
        assert_eq!(show("夜话", None, Sort::Title), [2]);
        assert_eq!(show("", Some("en"), Sort::Title), [0]);
        assert_eq!(languages(&all), ["zh", "en"]);
        assert_eq!(Sort::from_tag(Sort::Title.tag()), Sort::Title);
        assert_eq!(Sort::from_tag("?"), Sort::Recent);
    }

    #[test]
    fn a_comic_can_be_put_into_a_series() {
        let mut one = comic("Night Cats", &[10], 1);
        one.series_key = series::parse("Night Cats").key;
        let mut other = comic("scan 0042", &[], 2);
        rename(&mut other, "Night Cats 2", "Night Cats", "2,5").unwrap();
        assert_eq!(other.volume, [25]);
        assert_eq!(other.series_key, one.series_key);
        assert_eq!(
            cards(&[one, other.clone()], "", None, Sort::Recent).len(),
            1
        );
        assert!(rename(&mut other, " ", "x", "1").is_err());
        assert!(rename(&mut other, "x", "y", "two").is_err());
        assert!(rename(&mut other, "x", "", "2").is_err());
        rename(&mut other, "Alone", "", "").unwrap();
        assert_eq!((other.series.as_str(), other.volume.len()), ("Alone", 0));
        // Labels that are no plain number stay when they are not touched.
        other.volume = vec![10, 30];
        rename(&mut other, "Alone", "Alone", "1·3").unwrap();
        assert_eq!(other.volume, [10, 30]);
    }
}
