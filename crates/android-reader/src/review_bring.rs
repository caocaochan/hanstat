//! Import from Anki and from tables, export, and the options of decks and
//! memory for the Kotlin side, over [`hanstat_review::bring`],
//! [`hanstat_review::table`] and [`hanstat_review::options`]. The desktop
//! uses the same. Calls belong off the UI thread, except where they say so.
use crate::ReaderError;
use crate::review::{ReviewCard, card_of, error};
use crate::review_desk::{ReviewDesk, text};
use hanstat_reading_core::lang::Lang;
use hanstat_review::anki::export;
use hanstat_review::anki::package::Origin;
use hanstat_review::bring::{self, Choice, Now, Opened, ROLES, count, role_name, size};
use hanstat_review::desk::Desk;
use hanstat_review::make;
use hanstat_review::options::{self, Change};
use hanstat_review::own::Own;
use hanstat_review::store::Role;
use hanstat_review::table::{Shape, Table, targets, why};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

fn from_text<T: DeserializeOwned>(text: &str) -> Result<T, ReaderError> {
    serde_json::from_str(text).map_err(error)
}

/// The fields with what each role is called.
fn with_names(fields: &bring::Fields) -> Result<Value, ReaderError> {
    let mut out = serde_json::to_value(fields).map_err(error)?;
    out["about"] = json!(count(fields.notes, "note"));
    Ok(out)
}

/// What a field can hold: the key, and what it is called.
#[uniffi::export]
pub fn review_roles() -> String {
    let all: Vec<_> = ROLES
        .iter()
        .map(|r| json!({"key": r.0, "name": role_name(r.0)}))
        .collect();
    json!(all).to_string()
}

/// The next smaller or larger limit of repeats. `None`: there is none.
#[uniffi::export]
pub fn review_other_limit(now: Option<u32>, by: i32) -> Option<u32> {
    options::other_limit(now, by)
}

/// A file from Anki, open to be chosen from.
#[derive(uniffi::Object)]
pub struct ReviewPackage {
    desk: Arc<Desk>,
    opened: Arc<Opened>,
}

#[uniffi::export]
impl ReviewPackage {
    /// `from`, `media`, `decks` and the note types in `kinds`.
    pub fn view(&self) -> Result<String, ReaderError> {
        let o = &self.opened;
        let names = o.deck_names();
        let decks = o.found.decks.iter().zip(names);
        let decks: Vec<_> = decks
            .map(|(d, (name, depth))| {
                json!({"id": d.id, "name": name, "depth": depth, "cards": d.cards})
            })
            .collect();
        let kinds: Result<Vec<_>, _> = o.kinds.iter().map(with_names).collect();
        text(&json!({
            "from": o.from, "media": o.found.media, "decks": decks, "kinds": kinds?,
        }))
    }

    /// Takes a deck with everything inside it, or leaves it all out. Quick.
    pub fn toggle(&self, chosen: Vec<i64>, id: i64) -> Vec<i64> {
        let mut chosen: HashSet<i64> = chosen.into_iter().collect();
        self.opened.toggle(&mut chosen, id);
        chosen.into_iter().collect()
    }

    /// What the chosen decks hold. Quick.
    pub fn totals(&self, chosen: Vec<i64>) -> Result<String, ReaderError> {
        let t = self.opened.totals(&chosen.into_iter().collect());
        text(&json!({
            "cards": t.cards,
            "reviews": count(t.reviews, "review"),
            "media": format!("{}, {}", count(t.media, "file"), size(t.media_size)),
        }))
    }

    /// Card `n` of a note type with these roles.
    pub fn preview(&self, kind: i64, n: u32, roles: String) -> Result<ReviewCard, ReaderError> {
        let roles: Vec<Role> = from_text(&roles)?;
        card_of(self.opened.preview(kind, n, &roles).map_err(error)?)
    }

    /// `roles`: those the user has checked, by note type.
    pub fn bring(
        &self,
        decks: Vec<i64>,
        schedule: bool,
        media: bool,
        roles: String,
    ) -> Result<(), ReaderError> {
        let roles: HashMap<i64, Vec<Role>> = from_text(&roles)?;
        let choice = Choice {
            decks: decks.into_iter().collect(),
            schedule,
            media,
            roles,
        };
        self.desk.bring(&self.opened, choice).map_err(error)?;
        Ok(())
    }
}

/// A CSV or TSV file, and how it becomes cards.
#[derive(uniffi::Object)]
pub struct ReviewTable {
    desk: Arc<Desk>,
    table: Arc<Table>,
    shape: Mutex<Shape>,
    decks: Vec<make::DeckName>,
}

impl ReviewTable {
    fn shape(&self) -> MutexGuard<'_, Shape> {
        self.shape.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[uniffi::export]
impl ReviewTable {
    pub fn view(&self) -> Result<String, ReaderError> {
        let (t, shape) = (&self.table, self.shape().clone());
        let places = targets(shape.own);
        let columns: Vec<_> = shape
            .columns
            .iter()
            .enumerate()
            .map(|(i, to)| {
                let (name, example) = t.column(i, shape.head);
                let at = places.iter().position(|p| p.0 == *to);
                json!({"name": name, "example": example, "to": at})
            })
            .collect();
        let decks = self.decks.iter();
        let decks: Vec<_> = decks.map(|d| json!({"id": d.id, "name": d.path})).collect();
        let rows = t.len(shape.head) as u32;
        let (good, bad) = t.count(&shape);
        let left_out = match bad {
            0 => String::new(),
            1 => format!("1 row is left out: {}.", why(shape.own)),
            n => format!(
                "{} rows are left out: {}.",
                bring::many(n.into()),
                why(shape.own)
            ),
        };
        text(&json!({
            "name": t.name, "rows": rows, "own": shape.own, "deck": shape.deck,
            "deck_name": shape.deck_name, "head": shape.head, "columns": columns, "decks": decks,
            "places": places.iter().map(|p| p.1).collect::<Vec<_>>(), "good": good, "left_out": left_out,
            "about": format!("{} · {}", count(rows, "row"), count(t.columns as u32, "column")),
        }))
    }

    /// `word`, `sides` or `gaps`.
    pub fn set_own(&self, own: String) -> Result<(), ReaderError> {
        let own: Own = serde_json::from_value(json!(own)).map_err(error)?;
        let mut shape = self.shape();
        if shape.own != own {
            shape.columns = self.table.guess_columns(own, shape.head);
            shape.own = own;
        }
        Ok(())
    }

    pub fn set_head(&self, head: bool) {
        self.shape().head = head;
    }

    /// `None`: a new one with the name of the table.
    pub fn set_deck(&self, deck: Option<i64>) {
        self.shape().deck = deck;
    }

    /// `to`: one of `places`.
    pub fn set_column(&self, column: u32, to: u32) {
        let mut shape = self.shape();
        let place = targets(shape.own).get(to as usize).map(|p| p.0);
        if let Some(place) = place {
            shape.set(column as usize, place);
        }
    }

    pub fn preview(&self, n: u32) -> Result<ReviewCard, ReaderError> {
        let shape = self.shape().clone();
        card_of(self.table.preview(&shape, n as usize))
    }

    pub fn bring(&self) -> Result<(), ReaderError> {
        let shape = self.shape().clone();
        self.desk.bring_table(&self.table, shape).map_err(error)?;
        Ok(())
    }
}

#[uniffi::export]
impl ReviewDesk {
    /// A folder for a file on its way in. What is in it goes with the import.
    pub fn work_folder(&self) -> Result<String, ReaderError> {
        let work = &self.desk.places.work;
        std::fs::create_dir_all(work).map_err(error)?;
        Ok(work.to_string_lossy().into_owned())
    }

    /// An `.apkg` or `.colpkg`. `from`: what the user calls it.
    pub fn open_file(&self, path: String, from: String) -> Result<ReviewPackage, ReaderError> {
        let origin = Origin::File(PathBuf::from(path));
        let opened = Opened::open(&self.desk, origin, from).map_err(error)?;
        if opened.found.cards == 0 {
            return Err(error("There are no cards in it."));
        }
        Ok(ReviewPackage {
            desk: self.desk.clone(),
            opened: Arc::new(opened),
        })
    }

    pub fn open_table(&self, path: String, name: String) -> Result<ReviewTable, ReaderError> {
        let table = Table::open(&PathBuf::from(path), &name).map_err(error)?;
        Ok(ReviewTable {
            shape: Mutex::new(table.guess()),
            decks: self.desk.read(make::deck_names).map_err(error)?,
            table: Arc::new(table),
            desk: self.desk.clone(),
        })
    }

    /// The import or export that runs or has ended: `state` with `progress`,
    /// `report` or `error`. `None`: there is none. Quick.
    pub fn run_now(&self) -> Result<Option<String>, ReaderError> {
        let Some(run) = self.desk.run() else {
            return Ok(None);
        };
        let mut out = match run.now() {
            Now::Running(p) => json!({"state": "running", "progress": p}),
            Now::Stopped => json!({"state": "stopped"}),
            Now::Failed(e) => json!({"state": "failed", "error": e}),
            Now::Finished(f) => json!({"state": "finished", "report": *f}),
        };
        out["export"] = json!(run.is_export());
        out["rest"] = json!(run.is_rest());
        out["can_undo"] = json!(run.can_undo());
        text(&out).map(Some)
    }

    /// Quick.
    pub fn stop_run(&self) {
        if let Some(run) = self.desk.run() {
            run.stop();
        }
    }

    /// Quick. What has ended isn't shown again.
    pub fn close_run(&self) {
        self.desk.close_run();
    }

    pub fn undo_run(&self) -> Result<(), ReaderError> {
        let run = self.desk.run();
        run.map_or(Ok(()), |run| run.undo().map_err(error))
    }

    /// Takes notes as they are in Anki.
    pub fn use_theirs(&self, guids: Vec<String>) -> Result<(), ReaderError> {
        let run = self.desk.run();
        run.map_or(Ok(()), |run| {
            run.use_theirs(guids.into_iter().collect()).map_err(error)
        })
    }

    /// The pictures an import could not finish before the app ended.
    pub fn go_on(&self) -> Result<(), ReaderError> {
        self.desk.go_on().map_err(error)
    }

    // -------------------------------------------------------- fields

    /// The fields of a note type that is here, because of this note.
    pub fn fields(&self, kind: i64, note: i64) -> Result<String, ReaderError> {
        let read = self.desk.read(move |db| bring::fields_here(db, kind, note));
        text(&with_names(&read.map_err(error)?)?)
    }

    pub fn preview_fields(
        &self,
        kind: i64,
        n: u32,
        roles: String,
    ) -> Result<ReviewCard, ReaderError> {
        let roles: Vec<Role> = from_text(&roles)?;
        let media = self.desk.places.media.clone();
        let read = self
            .desk
            .read(move |db| bring::preview_here(db, &media, kind, n, &roles));
        card_of(read.map_err(error)?)
    }

    pub fn use_fields(&self, kind: i64, roles: String) -> Result<(), ReaderError> {
        let roles: Vec<Role> = from_text(&roles)?;
        let write = move |s: &mut hanstat_review::Store| bring::use_fields(s, kind, roles);
        self.desk.write(write).map_err(error)
    }

    // --------------------------------------------------------- decks

    /// [`options::DeckView`].
    pub fn deck(&self, id: i64) -> Result<String, ReaderError> {
        text(&self.desk.deck(id).map_err(error)?)
    }

    /// `what` is a field of [`options::DeckView`], `value` its new value.
    pub fn change_deck(&self, id: i64, what: String, value: String) -> Result<String, ReaderError> {
        let change = match what.as_str() {
            "name" => Change::Name(from_text(&value)?),
            "lang" => Change::Lang(from_text::<Option<Lang>>(&value)?),
            "new" => Change::New(from_text(&value)?),
            "order" => Change::Order(from_text(&value)?),
            "retention" => Change::Retention(from_text(&value)?),
            "ask" => Change::Ask(from_text(&value)?),
            "apart" => Change::Apart(from_text(&value)?),
            "known" => Change::Known(from_text(&value)?),
            _ => return Err(error("There is no such option.")),
        };
        text(&self.desk.change_deck(id, change).map_err(error)?)
    }

    // -------------------------------------------------------- memory

    /// `work`: what each percentage from 70 to 97 costs, `fit` with `{date}`
    /// for the day `fitted`, `can_fit`, and `moved` in words.
    pub fn memory(&self) -> Result<String, ReaderError> {
        let m = self.desk.memory().map_err(error)?;
        let work: HashMap<String, String> = m
            .loads
            .iter()
            .map(|l| {
                let work = m.work(f64::from(l.percent) / 100.0);
                (l.percent.to_string(), work)
            })
            .collect();
        text(&json!({
            "work": work, "fitted": m.fitted, "fit": m.last_fit(|_| "{date}".into()),
            "can_fit": m.can_fit(), "moved": m.moved, "moved_cards": count(m.moved, "card"),
        }))
    }

    /// Some seconds.
    pub fn fit_now(&self) -> Result<(), ReaderError> {
        self.desk.fit_now().map_err(error)
    }

    /// What has moved, such as `865 cards`.
    pub fn reschedule(&self) -> Result<String, ReaderError> {
        Ok(count(self.desk.reschedule().map_err(error)?, "card"))
    }

    // -------------------------------------------------------- export

    /// All decks with the cards that are in themselves.
    pub fn export_decks(&self) -> Result<String, ReaderError> {
        let (summary, _) = self.desk.start_page().map_err(error)?;
        let own = options::own_cards(&summary.decks);
        let decks = summary.decks.iter();
        let decks: Vec<_> = decks
            .map(|r| {
                let mine = own.get(&r.id).copied().unwrap_or(0);
                json!({"id": r.id, "parent": r.parent, "name": r.name, "depth": r.depth, "cards": r.cards, "own": mine})
            })
            .collect();
        text(&decks)
    }

    /// How large the pictures and sounds of these decks are.
    pub fn media_size(&self, decks: Vec<i64>) -> Result<String, ReaderError> {
        Ok(match self.desk.media_of(decks).map_err(error)? {
            0 => "there are none".into(),
            n => size(n),
        })
    }

    /// How large the pictures and sounds of these cards are.
    pub fn media_size_cards(&self, cards: Vec<i64>) -> Result<String, ReaderError> {
        Ok(match self.desk.media_of_cards(cards).map_err(error)? {
            0 => "there are none".into(),
            n => size(n),
        })
    }

    /// Writes a file for Anki. `decks`: `None` is the whole collection.
    pub fn send(
        &self,
        file: String,
        decks: Option<Vec<i64>>,
        schedule: bool,
        media: bool,
        older: bool,
    ) -> Result<(), ReaderError> {
        let options = export::Options {
            decks: decks.map(|d| d.into_iter().collect()),
            cards: None,
            schedule,
            media,
            older,
        };
        self.desk
            .send(PathBuf::from(file), options)
            .map_err(error)?;
        Ok(())
    }

    /// Writes only these cards to a file for Anki.
    pub fn send_cards(
        &self,
        file: String,
        cards: Vec<i64>,
        schedule: bool,
        media: bool,
        older: bool,
    ) -> Result<(), ReaderError> {
        let options = export::Options {
            decks: None,
            cards: Some(cards.into_iter().collect()),
            schedule,
            media,
            older,
        };
        self.desk
            .send(PathBuf::from(file), options)
            .map_err(error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(desk: &ReviewDesk) -> Value {
        for _ in 0..600 {
            let now: Value = serde_json::from_str(&desk.run_now().unwrap().unwrap()).unwrap();
            if now["state"] != "running" {
                return now;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("it does not end");
    }

    #[test]
    fn a_table_in_and_a_file_out_and_in() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        let desk = ReviewDesk::open(path("here"), vec![]).unwrap();
        std::fs::write(
            dir.path().join("words.csv"),
            "Wort,Pinyin,English,Beispiel\n忘掉,wàngdiào,to forget,我忘掉了。\n,x,y,z\n",
        )
        .unwrap();
        let table = desk
            .open_table(path("words.csv"), "words.csv".into())
            .unwrap();
        let v: Value = serde_json::from_str(&table.view().unwrap()).unwrap();
        assert_eq!((v["good"].as_u64(), v["rows"].as_u64()), (Some(1), Some(2)));
        assert_eq!(
            v["places"][v["columns"][3]["to"].as_u64().unwrap() as usize],
            "Sentence"
        );
        assert!(table.preview(0).unwrap().blocks.contains("忘掉"));
        table.bring().unwrap();
        let now = wait(&desk);
        assert_eq!(
            (&now["state"], &now["can_undo"]),
            (&json!("finished"), &json!(true))
        );
        desk.close_run();
        assert!(desk.run_now().unwrap().is_none());

        let decks: Value = serde_json::from_str(&desk.export_decks().unwrap()).unwrap();
        let id = decks[0]["id"].as_i64().unwrap();
        let deck: Value = serde_json::from_str(
            &desk
                .change_deck(id, "ask".into(), "\"sentence\"".into())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(deck["ask"], "sentence");
        assert!(desk.change_deck(id, "lang".into(), "\"zh\"".into()).is_ok());
        desk.send(path("out.apkg"), Some(vec![id]), true, true, false)
            .unwrap();
        assert_eq!(wait(&desk)["state"], "finished");
        desk.close_run();

        let other = ReviewDesk::open(path("there"), vec![]).unwrap();
        let file = other
            .open_file(path("out.apkg"), "out.apkg".into())
            .unwrap();
        let v: Value = serde_json::from_str(&file.view().unwrap()).unwrap();
        let (deck, kind) = (v["decks"][0]["id"].as_i64().unwrap(), &v["kinds"][0]);
        assert_eq!(file.toggle(vec![], deck), [deck]);
        assert!(
            file.preview(kind["kind"].as_i64().unwrap(), 0, kind["roles"].to_string())
                .is_ok()
        );
        file.bring(vec![deck], true, true, "{}".into()).unwrap();
        assert_eq!(wait(&other)["report"]["title"], "Your cards are here");
        assert!(other.memory().is_ok());
    }
}
