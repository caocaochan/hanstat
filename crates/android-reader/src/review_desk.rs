//! The Review tab for the Kotlin side, over the same [`Desk`] and [`Study`] as
//! the desktop's. What a screen shows comes as JSON; calls that read or write
//! belong off the UI thread, those of a round return at once.
use crate::ReaderError;
use crate::review::{ReviewCard, card_of, error};
use hanstat_review::about;
use hanstat_review::desk::{Desk, Places};
use hanstat_review::own::Own;
use hanstat_review::schedule::span;
use hanstat_review::store::{Act, Deck, now_ms};
use hanstat_review::study::{Shown, Step, Study, What};
use hanstat_review::today;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, PoisonError, RwLock};

/// From this moment on local time is so many minutes ahead of UTC.
#[derive(Clone, Copy, uniffi::Record)]
pub struct ReviewZone {
    pub from: i64,
    pub minutes: i32,
}

/// The round has something new. Called from any thread.
#[uniffi::export(with_foreign)]
pub trait ReviewNews: Send + Sync {
    fn changed(&self);
}

#[derive(uniffi::Enum)]
pub enum ReviewWhat {
    All,
    Deck { id: i64 },
    Ahead,
    Cards { ids: Vec<i64> },
    Practice { ids: Vec<i64> },
}

#[derive(uniffi::Object)]
pub struct ReviewDesk {
    pub(crate) desk: Arc<Desk>,
    zones: Arc<RwLock<Vec<ReviewZone>>>,
}

fn minutes(zones: &[ReviewZone], at: i64) -> i32 {
    let n = zones.partition_point(|z| z.from <= at);
    zones.get(n.saturating_sub(1)).map_or(0, |z| z.minutes)
}

pub(crate) fn text(value: &impl serde::Serialize) -> Result<String, ReaderError> {
    serde_json::to_string(value).map_err(error)
}

impl ReviewDesk {
    fn act(
        &self,
        label: &'static str,
        f: impl FnOnce(&Act) -> hanstat_review::Result<()> + Send + 'static,
    ) -> Result<(), ReaderError> {
        self.desk.write(move |s| s.act(label, f)).map_err(error)
    }

    fn quietly(
        &self,
        f: impl FnOnce(&Act) -> hanstat_review::Result<()> + Send + 'static,
    ) -> Result<(), ReaderError> {
        self.desk.write(move |s| s.quietly(f)).map_err(error)
    }

    fn change(
        &self,
        label: &'static str,
        id: i64,
        f: impl FnOnce(&mut Deck) + Send + 'static,
    ) -> Result<(), ReaderError> {
        self.act(label, move |act| {
            if let Some(mut deck) = Deck::read(act, id)? {
                f(&mut deck);
                act.put_deck(deck)?;
            }
            Ok(())
        })
    }
}

#[uniffi::export]
impl ReviewDesk {
    /// `zones`: the first one begins before all reviews.
    #[uniffi::constructor]
    pub fn open(folder: String, zones: Vec<ReviewZone>) -> Result<Self, ReaderError> {
        let zones = Arc::new(RwLock::new(zones));
        let of = zones.clone();
        let offset = move |at| minutes(&of.read().unwrap_or_else(PoisonError::into_inner), at);
        let places = Places::within(Path::new(&folder));
        let desk = Desk::open(places, Arc::new(offset)).map_err(error)?;
        Ok(Self { desk, zones })
    }

    /// The user is somewhere else.
    pub fn set_zones(&self, zones: Vec<ReviewZone>) {
        *self.zones.write().unwrap_or_else(PoisonError::into_inner) = zones;
    }

    /// The daily copy and the weekly fitting, in the background.
    pub fn tend(&self) {
        self.desk.tend();
    }

    /// Waits until everything is on the disk.
    pub fn flush(&self) {
        self.desk.flush();
    }

    /// [`today::Summary`] with what it works out: `end`, `new_left`,
    /// `minutes`, `tomorrow_minutes`, and `shown`, the decks in open ones.
    pub fn start_page(&self) -> Result<String, ReaderError> {
        let (summary, end) = self.desk.start_page().map_err(error)?;
        let mut page = serde_json::to_value(&summary).map_err(error)?;
        let shown: Vec<i64> = summary.shown().map(|r| r.id).collect();
        page["end"] = json!(end);
        page["new_left"] = json!(summary.new_left());
        page["minutes"] = json!(summary.minutes(summary.counts.all()));
        page["tomorrow_minutes"] = json!(summary.minutes(summary.tomorrow));
        page["shown"] = json!(shown);
        text(&page)
    }

    /// [`today::Day`].
    pub fn day(&self, day: i32) -> Result<String, ReaderError> {
        text(&self.desk.day(day).map_err(error)?)
    }

    /// [`about::About`].
    pub fn about(&self, card: i64) -> Result<Option<String>, ReaderError> {
        let read = self
            .desk
            .read(move |db| about::read(db, card, now_ms()))
            .map_err(error)?;
        read.as_ref().map(text).transpose()
    }

    pub fn rename_deck(&self, id: i64, name: String) -> Result<(), ReaderError> {
        self.change("Rename deck", id, |d| d.name = name)
    }

    pub fn move_deck(&self, id: i64, parent: Option<i64>) -> Result<(), ReaderError> {
        self.change("Move deck", id, move |d| d.parent = parent)
    }

    pub fn pause_deck(&self, id: i64, paused: bool) -> Result<(), ReaderError> {
        let label = if paused {
            "Pause deck"
        } else {
            "Go on with deck"
        };
        self.change(label, id, move |d| d.paused = paused)
    }

    pub fn delete_deck(&self, id: i64) -> Result<(), ReaderError> {
        self.act("Delete deck", move |act| act.delete_deck(id, None))
    }

    /// Creates a new deck for `lang` and assigns it as the `+` target deck for that language.
    pub fn add_plus_deck(&self, name: String, lang: String) -> Result<i64, ReaderError> {
        let parsed = hanstat_reading_core::lang::Lang::from_code(&lang)
            .ok_or_else(|| error(format!("Unknown language: {lang}")))?;
        self.desk
            .write(move |s| {
                s.act("Add deck", move |act| {
                    let deck = act.add_deck(&name, None, Some(parsed))?;
                    let mut rules = hanstat_review::rules::Rules::read(act)?;
                    rules.set_plus_deck(parsed, Some(deck.id));
                    rules.save(act)?;
                    Ok(deck.id)
                })
            })
            .map_err(error)
    }

    pub fn fold_deck(&self, id: i64, open: bool) -> Result<(), ReaderError> {
        self.quietly(move |act| today::fold(act, id, open))
    }

    /// So many more new cards on this day.
    pub fn more_new(&self, day: i32, n: u32) -> Result<(), ReaderError> {
        self.quietly(move |act| today::more_new(act, day, n))
    }

    /// The rules as `start_page` gives them, changed.
    pub fn set_rules(&self, rules: String) -> Result<(), ReaderError> {
        let rules: hanstat_review::rules::Rules = serde_json::from_str(&rules).map_err(error)?;
        self.desk.set_rules(rules).map_err(error)
    }

    /// What was undone, or None: there was nothing.
    pub fn undo(&self) -> Result<Option<String>, ReaderError> {
        let undo = |s: &mut hanstat_review::Store| Ok(s.undo()?.map(|u| u.action.label));
        self.desk.write(undo).map_err(error)
    }

    pub fn study(&self, what: ReviewWhat, news: Arc<dyn ReviewNews>) -> ReviewStudy {
        let what = match what {
            ReviewWhat::All => What::All,
            ReviewWhat::Deck { id } => What::Deck(id),
            ReviewWhat::Ahead => What::Ahead,
            ReviewWhat::Cards { ids } => What::Cards(ids),
            ReviewWhat::Practice { ids } => What::Practice(ids),
        };
        ReviewStudy(Study::start(&self.desk, what, move || news.changed()))
    }
}

#[derive(uniffi::Record)]
pub struct ReviewView {
    /// Everything around the card, and `card`: its number, deck, flag, tags,
    /// book and when each answer brings it back.
    pub json: String,
    /// The card itself, unless it is the one of the turn that was asked with.
    pub card: Option<ReviewCard>,
    /// 0: there is no card.
    pub turn: u64,
}

/// A round. It ends when it is dropped.
#[derive(uniffi::Object)]
pub struct ReviewStudy(Arc<Study>);

impl ReviewStudy {
    pub(crate) fn edit(&self, draft: hanstat_review::edit::Draft) -> bool {
        let here = matches!(&self.0.view().step, Step::Card(s) if Some(s.card.note) == draft.note);
        if here {
            self.0.edit(draft);
        }
        here
    }
}

fn around(shown: &Shown) -> Value {
    let dates = shown.choices.as_ref().map(|c| c.map(|c| span(c.days)));
    json!({
        "id": shown.card.id, "note": shown.card.note, "word": shown.word, "lang": shown.lang.map(|l| l.tag()), "kind": Own::of(shown.kind).is_none().then_some(shown.kind), "own": Own::of(shown.kind), "deck": shown.card.deck, "flag": shown.card.flag,
        "tags": shown.tags, "source": shown.source, "fresh": shown.fresh_sentence, "dates": dates,
    })
}

#[uniffi::export]
impl ReviewStudy {
    /// `have`: the turn whose card the screen has already.
    pub fn view(&self, have: u64) -> Result<ReviewView, ReaderError> {
        let v = self.0.view();
        let (mut card, mut turn) = (None, 0);
        let step = match &v.step {
            Step::Loading => json!({"step": "loading"}),
            Step::Done { later } => json!({"step": "done", "later": later}),
            Step::Failed(e) => json!({"step": "failed", "error": e}),
            Step::Card(shown) => {
                turn = shown.turn << 16 | u64::from(shown.redrawn);
                if turn != have {
                    card = Some(card_of((*shown.drawn).clone())?);
                }
                json!({"step": "card", "card": around(shown)})
            }
        };
        let mut all = json!({
            "left": v.left, "part": v.part, "left_ms": v.left_ms, "undo": v.undo,
            "practice": v.practice, "tally": v.tally, "problem": v.problem,
            "leech": v.leech, "new_medals": v.new_medals,
        });
        if let (Value::Object(all), Value::Object(step)) = (&mut all, step) {
            all.extend(step);
        }
        Ok(ReviewView {
            json: text(&all)?,
            card,
            turn,
        })
    }

    /// 1 Again to 4 Easy.
    pub fn answer(&self, rating: u8) {
        self.0.answer(rating);
    }
    pub fn pause(&self) {
        self.0.pause();
    }
    pub fn pause_until_tomorrow(&self) {
        self.0.pause_until_tomorrow();
    }
    pub fn delete(&self) {
        self.0.delete();
    }
    pub fn flag(&self, flag: u8) {
        self.0.flag(flag);
    }
    pub fn tag(&self, tags: Vec<String>) {
        self.0.tag(tags);
    }
    /// Converts the active card's note to another card type (`word`, `write`, `sides`, `gaps`).
    pub fn convert_kind(&self, own: String) -> Result<(), ReaderError> {
        let own: Own = serde_json::from_value(Value::String(own)).map_err(error)?;
        self.0.convert_kind(own);
        Ok(())
    }
    /// A note type changed: its cards look another way.
    pub fn draw_again(&self) {
        self.0.draw_again();
    }
    pub fn undo(&self) -> Option<String> {
        self.0.undo().map(str::to_owned)
    }
    /// Tries again to save.
    pub fn save(&self) {
        self.0.save();
    }
    /// A card has come back after the end.
    pub fn go_on_later(&self) {
        self.0.go_on_later();
    }
    /// The user has read the hint about a card that won't stick.
    pub fn leech_seen(&self) {
        self.0.leech_seen();
    }
    /// Pauses the card that won't stick.
    pub fn pause_leech(&self) {
        self.0.pause_leech();
    }
    /// Shows another sentence from the user's books for the leech card.
    pub fn show_another_sentence(&self) -> bool {
        self.0.show_another_sentence()
    }
    /// The cards that come next, so that their pictures can be read.
    pub fn ahead(&self) -> Result<Vec<ReviewCard>, ReaderError> {
        let ahead = self.0.ahead();
        ahead.iter().map(|d| card_of((**d).clone())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_time_of_a_moment() {
        let zone = |from, minutes| ReviewZone { from, minutes };
        let zones = [zone(i64::MIN, 60), zone(1000, 120), zone(2000, 60)];
        let at = [0, 999, 1000, 1999, 2000].map(|at| minutes(&zones, at));
        assert_eq!(at, [60, 60, 120, 120, 60]);
        assert_eq!(minutes(&[], 5), 0);
    }

    struct News(std::sync::mpsc::Sender<()>);
    impl ReviewNews for News {
        fn changed(&self) {
            let _ = self.0.send(());
        }
    }

    #[test]
    fn a_round_through_the_bindings() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_string_lossy().into_owned();
        let desk = ReviewDesk::open(folder, vec![]).unwrap();
        let size = hanstat_review::sample::Size {
            cards: 60,
            reviews: 600,
            media: 0,
        };
        let fill = move |s: &mut hanstat_review::Store| {
            hanstat_review::sample::fill(s, size, None, now_ms())
        };
        desk.desk.write(fill).unwrap();
        let page: Value = serde_json::from_str(&desk.start_page().unwrap()).unwrap();
        assert_eq!(page["cards"], 60);
        assert_eq!(page["shown"].as_array().map(Vec::len), Some(3));
        let (tx, rx) = std::sync::mpsc::channel();
        let study = desk.study(ReviewWhat::All, Arc::new(News(tx)));
        let wait = |have| loop {
            let v = study.view(have).unwrap();
            if v.turn != have && v.turn != 0 {
                break v;
            }
            rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
        };
        let first = wait(0);
        let around: Value = serde_json::from_str(&first.json).unwrap();
        assert_eq!(around["card"]["dates"].as_array().map(Vec::len), Some(4));
        assert!(first.card.is_some() && study.view(first.turn).unwrap().card.is_none());
        study.answer(3);
        assert!(wait(first.turn).card.is_some());
        assert_eq!(study.undo().as_deref(), Some("Answer"));
        desk.flush();
        let id = around["card"]["id"].as_i64().unwrap();
        // A card that is changed comes again, as the same turn.
        let now = wait(0);
        let editor = desk.edit(around["card"]["note"].as_i64().unwrap()).unwrap();
        editor.typed(Some(0), "忘掉".into());
        assert!(editor.save_studied(&study));
        let changed = wait(now.turn);
        assert!(changed.card.is_some() && changed.turn >> 16 == now.turn >> 16);
        assert!(study.undo().is_some());
        assert_eq!(wait(changed.turn).turn >> 16, now.turn >> 16);
        desk.flush();
        assert!(desk.about(id).unwrap().is_some());
        assert!(desk.day(page["day"].as_i64().unwrap() as i32).is_ok());
    }
}
