//! One call per refresh, no callback across the bridge for each day.
use crate::ReaderError;
use hanstat_reading_core::progress::{ProgressScope, Snapshot};
fn error(e: impl ToString) -> ReaderError {
    ReaderError::Open {
        detail: e.to_string(),
    }
}
#[uniffi::export]
pub fn progress_overview(
    snapshot: String,
    book: Option<String>,
    start: i32,
    end: i32,
) -> Result<String, ReaderError> {
    let data: Snapshot = serde_json::from_str(&snapshot).map_err(error)?;
    let overview = data
        .overview(&ProgressScope {
            range: Some((start, end)),
            book,
        })
        .map_err(error)?;
    serde_json::to_string(&overview).map_err(error)
}
#[uniffi::export]
pub fn progress_range(
    today: i32,
    start: i32,
    end: i32,
    action: String,
) -> Result<Vec<i32>, ReaderError> {
    let (s, e) = ProgressScope {
        range: Some((start, end)),
        book: None,
    }
    .move_range(today, &action)
    .map_err(error)?;
    Ok(vec![s, e])
}
/// Only called on Android's IO worker. Keep the private DB out of native tracker storage.
#[uniffi::export]
pub fn progress_history(directory: String, request: String) -> Result<String, ReaderError> {
    let path = std::path::Path::new(&directory).join("progress.sqlite");
    let mut store = hanstat_reading_core::progress::history::Store::open(&path).map_err(error)?;
    let input = serde_json::from_str(&request).map_err(error)?;
    Ok(store.apply(input).map_err(error)?.to_string())
}

/// A pinned number of words leads the Overview, as on the desktop.
#[uniffi::export]
pub fn progress_lead(board: String, goals: String) -> Result<String, ReaderError> {
    let mut board = serde_json::from_str(&board).map_err(error)?;
    let goals = serde_json::from_str(&goals).map_err(error)?;
    hanstat_reading_core::progress::history::lead(&mut board, &goals);
    Ok(board.to_string())
}
/// The sections of Progress and their pages, for the rail of a wide screen.
#[uniffi::export]
pub fn progress_directory(lang: String) -> Result<String, ReaderError> {
    let lang = hanstat_reading_core::lang::Lang::from_code(&lang)
        .ok_or_else(|| error("Unknown language"))?;
    Ok(hanstat_reading_core::progress::directory::describe_all(lang).to_string())
}

#[uniffi::export]
pub fn progress_vocabulary(
    directory: String,
    input: crate::vocab::VocabSnapshotInput,
    clock: String,
    anki: String,
    books: String,
) -> Result<(), ReaderError> {
    use hanstat_reading_core::{
        lang::{Lang, PerLang},
        progress::history::{Store, anki_groups, vocabulary},
    };
    use serde_json::{Value, json};
    let mut store =
        Store::open(&std::path::Path::new(&directory).join("progress.sqlite")).map_err(error)?;
    let clock: Value = serde_json::from_str(&clock).map_err(error)?;
    let books: Value = serde_json::from_str(&books).map_err(error)?;
    let mut per = PerLang::default();
    for bucket in &input.per_lang {
        if let Some(l) = Lang::from_code(&bucket.lang) {
            per[l] = bucket.clone();
        }
    }
    let anki_words = (anki == "ready").then(|| crate::vocab::anki_words(&per));
    for l in Lang::ALL {
        let b = &per[l];
        let levels = if l.is_zh() {
            vec![
                ("hsk", &input.hsk2025_levels),
                ("2021", &input.hsk2021_levels),
                ("hsk2", &input.hsk2_levels),
                ("tocfl", &input.tocfl_levels),
            ]
        } else {
            vec![(l.tag(), &b.curriculum_levels)]
        };
        let mut sources=vec![
 ("manual",json!([{"status":"Listed","words":b.marked_known},{"status":"Unknown","words":b.marked_unknown}])),
 ("levels",Value::Array(levels.into_iter().map(|(code,levels)|json!({"status":"Listed","curriculum":code,"levels":levels})).collect())),
 ("lists",books[l.tag()]["lists"].clone()),
 ("books",books[l.tag()]["books"].clone()),
 ("across",json!([{"status":"Listed","words":books[l.tag()]["across"]}])),
 ("taken_back",json!([{"status":"Excluded","words":b.taken_back}]))];
        if anki != "off" {
            sources.push((
                "anki:ankidroid",
                anki_words
                    .as_ref()
                    .map(|w| anki_groups(w[l].iter().map(|(k, s)| (k, s))))
                    .unwrap_or_default(),
            ));
        }
        for mut v in vocabulary(l.tag(), input.match_script_variants, clock.clone(), sources) {
            if v["source"] == "anki:ankidroid" {
                v["threshold"] = clock["threshold"].clone();
                v["selection"] = clock["selections"][l.tag()].clone();
            }
            store.apply(v).map_err(error)?;
        }
    }
    Ok(())
}

#[uniffi::export]
pub fn progress_span(
    directory: String,
    request: String,
    text: String,
    cutter: Option<std::sync::Arc<crate::cut::ChineseCutter>>,
) -> Result<(), ReaderError> {
    let v: serde_json::Value = serde_json::from_str(&request).map_err(error)?;
    let lang = hanstat_reading_core::lang::Lang::from_code(v["lang"].as_str().unwrap_or_default())
        .ok_or_else(|| error("Unknown language"))?;
    let mut s = hanstat_reading_core::progress::history::Store::open(
        &std::path::Path::new(&directory).join("progress.sqlite"),
    )
    .map_err(error)?;
    let ja = lang.is_ja().then(crate::japanese::analyzer).flatten();
    s.span(v, &text, |t| {
        hanstat_analysis::encounters::words(
            t,
            lang,
            cutter.as_ref().map(|z| &z.0),
            ja.as_deref(),
            |t| {
                let mut items =
                    crate::korean::analyzer(crate::korean::morphology()?, &[])(&[t.to_owned()])
                        .ok()?;
                items.pop()
            },
        )
    })
    .map_err(error)
}

/// One Library book, for the sections that need its analysis.
#[derive(uniffi::Record)]
pub struct ShelfBook {
    pub id: String,
    pub title: String,
    pub author: String,
    pub series: String,
    pub volume: Option<i32>,
    /// The series was never set by hand, so the file may name it.
    pub guess: bool,
    pub collections: Vec<String>,
    pub finished: Option<i32>,
    pub added: Option<i32>,
    pub settings: String,
    pub style: Option<f32>,
    pub document: String,
    pub profile: String,
}
/// The Library's saved analysis, read once and kept until it changes.
#[derive(uniffi::Object)]
pub struct ProgressShelf(hanstat_reading_core::progress::history::shelf::Shelf);
#[uniffi::export]
impl ProgressShelf {
    #[uniffi::constructor]
    pub fn new(
        directory: String,
        books: Vec<ShelfBook>,
        lang: String,
        matcher: std::sync::Arc<crate::vocab::VocabMatcher>,
    ) -> Result<std::sync::Arc<Self>, ReaderError> {
        use hanstat_reading_core::progress::history::shelf::{Authors, Edition, Places, Shelf};
        use rayon::prelude::*;
        let lang = hanstat_reading_core::lang::Lang::from_code(&lang)
            .ok_or_else(|| error("Unknown language"))?;
        let fold = lang.is_zh() && matcher.matches_script_variants();
        let mut authors =
            Authors::open(&std::path::Path::new(&directory).join("progress-books.json"));
        let loaded = books
            .into_par_iter()
            .map(|b| {
                let path = std::path::PathBuf::from(&b.profile);
                let profile = crate::library::load_profile(&path);
                let places = profile
                    .is_some()
                    .then(|| crate::library::load_positions(&path))
                    .flatten();
                (b, profile, places)
            })
            .collect::<Vec<_>>();
        let mut shelf = Shelf::default();
        for (b, profile, places) in loaded {
            let mut info = Edition {
                id: b.id,
                title: b.title,
                author: b.author,
                series: b.series,
                volume: b.volume,
                collections: b.collections,
                finished: b.finished,
                added: b.added,
                settings: b.settings,
                style: b.style,
                ..Default::default()
            };
            authors.fill(&mut info, std::path::Path::new(&b.document), b.guess);
            let Some(profile) = profile else {
                shelf.missing(info);
                continue;
            };
            let names = matcher.book_names(profile.names.iter().map(String::as_str), lang);
            let sections = places
                .iter()
                .flat_map(|p| p.sections.iter().map(|s| (s.start, s.words)))
                .collect::<Vec<_>>();
            shelf.add(
                info,
                lang,
                fold,
                matcher.skip_hapax,
                &profile.words,
                places.as_ref().map(|p| Places {
                    sections: &sections,
                    hits: &p.words,
                }),
                |w| (matcher.status_of(w, lang).is_known(), names.marks(w)),
            );
        }
        authors.save();
        Ok(std::sync::Arc::new(Self(shelf)))
    }
    pub fn request(&self, directory: String, request: String) -> Result<String, ReaderError> {
        let path = std::path::Path::new(&directory).join("progress.sqlite");
        let mut store =
            hanstat_reading_core::progress::history::Store::open(&path).map_err(error)?;
        let input = serde_json::from_str(&request).map_err(error)?;
        Ok(store.view(input, Some(&self.0)).map_err(error)?.to_string())
    }
}

#[cfg(test)]
impl ProgressShelf {
    pub(crate) fn coverage(&self, id: &str) -> Option<(u64, u64)> {
        self.0.coverage(id)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_fixture_roundtrip() {
        let input = include_str!("../../reading-core/src/progress/fixture.json");
        let value: serde_json::Value =
            serde_json::from_str(&progress_overview(input.into(), None, 19994, 20000).unwrap())
                .unwrap();
        let f: serde_json::Value = serde_json::from_str(input).unwrap();
        assert_eq!(value["week"]["ms"], f["expected_week_ms"]);
        assert_eq!(value["today"]["ms"], f["expected_today_ms"]);
        assert_eq!(value["lifetime"]["ms"], f["expected_lifetime_ms"]);
        assert_eq!(value["as_of_ms"], f["as_of_ms"]);
        assert_eq!(
            progress_range(20000, 19994, 20000, "previous".into()).unwrap(),
            [19987, 19993]
        );
    }
}
