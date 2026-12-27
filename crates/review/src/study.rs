//! A round of studying. It is kept in memory: after an answer the next card
//! is there at once, while the [`Desk`] saves the answer and gets the cards
//! after it ready.

use crate::browse::LEECH;
use crate::card::{self, Drawn, Place};
use crate::day::Today;
use crate::desk::Desk;
use crate::edit::Draft;
use crate::fresh::{self, FreshSentence};
use crate::medals::{self, Medal};
use crate::memory::Models;
use crate::queue::{self, Before, Counts, Session};
use crate::rules::Decks;
use crate::schedule::{self, Choice};
use crate::store::{Act, Card, How, Kind, Note, Phase, Review, Source, id_at, now_ms};
use crate::{Result, Store, today, undo};
use hanstat_reading_core::lang::Lang;
use rusqlite::{Connection, OptionalExtension};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Cards that are made ready behind the one on the screen.
const AHEAD: usize = 3;
/// Whoever leaves the desk for longer didn't think about the card.
const LONGEST_LOOK: i64 = 60_000;

/// Which cards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    All,
    /// With the decks inside it.
    Deck(i64),
    /// Those of the next day that has any.
    Ahead,
    /// These, whether they are due or not.
    Cards(Vec<i64>),
    /// These, without changing their dates.
    Practice(Vec<i64>),
}

/// The card on the screen.
#[derive(Clone, Debug)]
pub struct Shown {
    /// Another number each time a card comes up.
    pub turn: u64,
    /// How often its face has changed since, by an edit or its undo.
    pub redrawn: u32,
    pub card: Card,
    pub word: String,
    pub lang: Option<Lang>,
    pub drawn: Arc<Drawn>,
    pub tags: Vec<String>,
    /// Its note type.
    pub kind: i64,
    pub source: Option<Source>,
    /// Another sentence from parts of the user's books already read (shown on
    /// 1 in 4 mature repeats, or on request from the leech sheet). Never alters
    /// the stored card.
    pub fresh_sentence: Option<FreshSentence>,
    /// What each answer does. `None`: only practice.
    pub choices: Option<[Choice; 4]>,
}

#[derive(Clone, Debug, Default)]
pub enum Step {
    /// The first card is read.
    #[default]
    Loading,
    Card(Arc<Shown>),
    /// `later`: when a card comes back today.
    Done {
        later: Option<i64>,
    },
    /// Nothing could be read.
    Failed(String),
}

/// A card that was forgotten again and again: the user is asked once whether
/// something else may help. It is one of those before the present one.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Leech {
    pub card: i64,
    pub note: i64,
    pub word: String,
    pub forgotten: u32,
    /// Number of alternative sentences found in parts of books already read.
    pub more_sentences: u32,
}

/// What was done in this round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Tally {
    pub answers: u32,
    pub cards: u32,
    /// Cards that were known at the first try.
    pub remembered: u32,
    pub took_ms: u64,
    /// Words that became known: they come back after days, for the first time.
    pub known: u32,
}

/// All that the screen shows around the card.
#[derive(Clone, Debug)]
pub struct View {
    pub step: Step,
    pub left: Counts,
    /// How much of the round is done, from 0 to 1.
    pub part: f32,
    pub left_ms: Option<u64>,
    /// What undo would take back.
    pub undo: Option<&'static str>,
    pub practice: bool,
    pub tally: Tally,
    /// An answer could not be saved. It is kept and tried again.
    pub problem: Option<String>,
    pub leech: Option<Leech>,
    /// Medals unlocked by finishing this round.
    pub new_medals: Vec<Medal>,
}

struct Ready {
    card: Card,
    lang: Option<Lang>,
    drawn: Arc<Drawn>,
    note: Note,
    /// What the note is about, on one line.
    word: String,
    fresh_sentence: Option<FreshSentence>,
}

impl Ready {
    fn read(
        db: &Connection,
        desk: &Desk,
        decks: &Decks,
        id: i64,
        today_day: Option<i32>,
    ) -> Result<Option<Self>> {
        let Some(card) = Card::read(db, id)? else {
            return Ok(None);
        };
        let Some(note) = Note::read(db, card.note)? else {
            return Ok(None);
        };
        let Some(kind) = Kind::read(db, note.kind)? else {
            return Ok(None);
        };
        let place = Place::of(decks, &card);
        let mut drawn = card::draw(db, &desk.places.media, &kind, &note, card.ord, &place)?;
        let word = today::headline(&note, &kind.roles).0;
        let lang = note
            .lang
            .or_else(|| decks.path(card.deck).find_map(|d| d.lang));
        let mut fresh_sentence = None;
        if decks.rules.fresh_sentences
            && let Some(day) = today_day
            && let Some(lang) = lang
            && fresh::should_show_fresh(
                card.id,
                card.reps,
                card.days,
                card.memory.map(|m| m.stability),
                card.due_day,
                card.due_at,
                card.phase,
                day,
            )
        {
            let cur_sent = note
                .source
                .as_ref()
                .map(|s| s.sentence.as_str())
                .unwrap_or("");
            let found = desk.find_fresh_sentences(lang, &word, cur_sent, 4);
            if !found.is_empty() {
                let pick = found[(card.reps as usize) % found.len()].clone();
                fresh::apply_to_drawn(&mut drawn, &pick.sentence, &word);
                fresh_sentence = Some(pick);
            }
        }
        Ok(Some(Self {
            word,
            lang,
            drawn: Arc::new(drawn),
            card,
            note,
            fresh_sentence,
        }))
    }
}

/// Something done to a card.
#[derive(Clone, Debug)]
enum Change {
    Answer(Box<(Card, Review)>),
    Practice(Review),
    Pause,
    Hide(i32),
    Flag(u8),
    Tags(Vec<String>),
    /// Of the whole note.
    Edit(Arc<Draft>),
    /// Converts the note to another card type, preserving history.
    Kind(crate::own::Own),
    Delete,
}

impl Change {
    fn label(&self) -> &'static str {
        match self {
            Self::Answer(_) | Self::Practice(_) => "Answer",
            Self::Pause => "Pause card",
            Self::Hide(_) => "Pause until tomorrow",
            Self::Flag(_) => "Flag",
            Self::Tags(_) => "Tags",
            Self::Edit(_) => "Edit card",
            Self::Kind(_) => "Change card type",
            Self::Delete => "Delete card",
        }
    }

    fn save(&self, act: &Act, card: i64) -> Result<()> {
        match self {
            Self::Answer(a) => act.answer(&a.0, &a.1),
            Self::Practice(r) => act.put_review(r),
            Self::Pause => act.pause(&[card], true),
            Self::Hide(day) => act.hide(&[card], Some(*day)),
            Self::Flag(flag) => act.flag(&[card], *flag),
            Self::Delete => act.delete_cards(&[card]),
            // It was checked; should the note be gone meanwhile, trying again
            // would keep everything after it from the disk.
            Self::Edit(draft) => match draft.write(act) {
                Err(crate::Error::Said(_)) => Ok(()),
                done => done.map(drop),
            },
            Self::Kind(own) => match crate::edit::convert_notes(act, &[card], *own) {
                Err(crate::Error::Said(_)) => Ok(()),
                done => done.map(drop),
            },
            Self::Tags(tags) => {
                let sql = "SELECT note FROM cards WHERE id=?1";
                let note = act.query_row(sql, [card], |r| r.get(0)).optional()?;
                let note = note.map(|n| Note::read(act, n)).transpose()?.flatten();
                let Some(mut note) = note else {
                    return Ok(());
                };
                note.tags.clone_from(tags);
                act.put_note(note)
            }
        }
    }
}

/// To be saved, in order.
enum Work {
    Do(u64, i64, Change),
    /// Takes back the change with this number.
    Undo(u64, Arc<Ready>),
}

/// How to take back a change here.
struct Past {
    key: u64,
    label: &'static str,
    /// `None`: the card stayed.
    before: Option<Before>,
    ready: Arc<Ready>,
    /// The card after an answer.
    after: Option<Card>,
    answered: bool,
    /// It isn't the one on the screen.
    aside: bool,
}

struct Answered {
    card: i64,
    note: i64,
    rating: u8,
    took: u32,
    known: bool,
}

#[derive(Default)]
struct Round {
    decks: Option<Decks>,
    models: Option<Models>,
    today: Option<Today>,
    pace: Option<u32>,
    session: Session,
    ready: HashMap<i64, Arc<Ready>>,
    asked: HashSet<i64>,
    /// Given out by [`Study::ahead`].
    told: HashSet<i64>,
    step: Step,
    turn: u64,
    /// When the card came up.
    since: i64,
    /// How much of the time since then went into changing the card.
    writing: i64,
    past: VecDeque<Past>,
    answers: Vec<Answered>,
    leech: Option<(Leech, Arc<Ready>, Vec<FreshSentence>)>,
    medals_checked: bool,
    new_medals: Vec<Medal>,
    next_key: u64,
    work: VecDeque<Work>,
    problem: Option<String>,
}

impl Round {
    fn shown(&self) -> Option<(Arc<Shown>, Arc<Ready>)> {
        let Step::Card(shown) = &self.step else {
            return None;
        };
        let ready = self.ready.get(&shown.card.id)?;
        Some((shown.clone(), ready.clone()))
    }

    /// The same card is still on the screen, with another flag or tag.
    fn put_in_place(&mut self, ready: Arc<Ready>) {
        if let Step::Card(shown) = &self.step
            && shown.card.id == ready.card.id
        {
            self.step = Step::Card(Arc::new(Shown {
                redrawn: shown.redrawn + u32::from(shown.drawn != ready.drawn),
                card: ready.card.clone(),
                word: ready.word.clone(),
                lang: ready.lang,
                tags: ready.note.tags.clone(),
                kind: ready.note.kind,
                drawn: ready.drawn.clone(),
                fresh_sentence: ready.fresh_sentence.clone(),
                ..Shown::clone(shown)
            }));
        }
        self.ready.insert(ready.card.id, ready);
    }

    fn did(
        &mut self,
        change: Change,
        ready: Arc<Ready>,
        before: Option<Before>,
        after: Option<Card>,
    ) {
        self.next_key += 1;
        self.past.push_back(Past {
            key: self.next_key,
            label: change.label(),
            answered: matches!(change, Change::Answer(_) | Change::Practice(_)),
            before,
            after,
            aside: false,
            ready: ready.clone(),
        });
        if self.past.len() > undo::KEPT as usize {
            self.past.pop_front();
        }
        let work = Work::Do(self.next_key, ready.card.id, change);
        self.work.push_back(work);
    }
}

fn tally(answers: &[Answered]) -> Tally {
    let mut cards = HashSet::new();
    let mut words = HashSet::new();
    let mut tally = Tally::default();
    for a in answers {
        tally.answers += 1;
        tally.took_ms += u64::from(a.took);
        if cards.insert(a.card) {
            tally.remembered += u32::from(a.rating > 1);
        }
        if a.known && words.insert(a.note) {
            tally.known += 1;
        }
    }
    tally.cards = cards.len() as u32;
    tally
}

/// Cards of the next day that has any.
pub fn ahead(db: &Connection, decks: &Decks, today: &Today) -> Result<Vec<i64>> {
    let mut q = db.prepare_cached(
        "SELECT id,deck,due_day FROM cards
         WHERE paused=0 AND due_day>?1 AND (hidden IS NULL OR hidden<=?1) ORDER BY due_day,id",
    )?;
    let active = decks.active(None);
    let mut out = vec![];
    let mut first = None;
    let mut rows = q.query([today.day])?;
    while let Some(r) = rows.next()? {
        let day: i32 = r.get(2)?;
        if first.is_some_and(|f| f != day) {
            break;
        }
        if active.contains(&r.get(1)?) {
            first = Some(day);
            out.push(r.get(0)?);
        }
    }
    Ok(out)
}

/// Every call returns at once. `changed` is called from other threads when
/// [`Study::view`] has something new that nobody asked for.
pub struct Study {
    desk: Arc<Desk>,
    what: What,
    round: Mutex<Round>,
    /// Steps of the undo list by change, for the thread that writes.
    steps: Mutex<HashMap<u64, i64>>,
    changed: Box<dyn Fn() + Send + Sync>,
}

impl Drop for Study {
    fn drop(&mut self) {
        self.desk.studying.fetch_sub(1, SeqCst);
    }
}

impl Study {
    pub fn start(
        desk: &Arc<Desk>,
        what: What,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        desk.studying.fetch_add(1, SeqCst);
        let study = Arc::new(Self {
            desk: desk.clone(),
            what,
            round: Mutex::default(),
            steps: Mutex::default(),
            changed: Box::new(changed),
        });
        study.begin();
        study
    }

    fn round(&self) -> MutexGuard<'_, Round> {
        self.round.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn practice(&self) -> bool {
        matches!(self.what, What::Practice(_))
    }

    /// Reads what is due, after everything is saved.
    fn begin(self: &Arc<Self>) {
        let study = self.clone();
        self.desk.write_later(move |_| {
            let desk = study.desk.clone();
            desk.read_later(move |db| {
                let mut round = study.round();
                if let Err(e) = study.read(db, &mut round) {
                    round.step = Step::Failed(e.to_string());
                }
                drop(round);
                (study.changed)();
            });
        });
    }

    fn read(self: &Arc<Self>, db: &Connection, round: &mut Round) -> Result<()> {
        let decks = Decks::read(db)?;
        let models = Models::read(db)?;
        let today = self.desk.today(&decks.rules);
        let deck = if let What::Deck(d) = self.what {
            Some(d)
        } else {
            None
        };
        let book_orders = self.desk.book_orders();
        round.session = match &self.what {
            What::All | What::Deck(_) => {
                Session::start_with_book(db, &decks, &models, deck, &today, &book_orders)?
            }
            What::Ahead => Session::of(db, &ahead(db, &decks, &today)?)?
                .with_learn_ahead(decks.rules.learn_ahead_ms()),
            What::Cards(cards) => {
                Session::of(db, cards)?.with_learn_ahead(decks.rules.learn_ahead_ms())
            }
            What::Practice(cards) => Session::of(db, cards)?,
        };
        round.pace = queue::pace(db)?;
        (round.decks, round.models, round.today) = (Some(decks), Some(models), Some(today));
        // The first card at once, the others after it.
        if let Some(id) = round.session.next(today.now)
            && let Some(decks) = &round.decks
            && let Some(ready) = Ready::read(db, &self.desk, decks, id, Some(today.day))?
        {
            round.ready.insert(id, Arc::new(ready));
        }
        self.go_on(round);
        Ok(())
    }

    /// Shows the next card and asks for the ones after it.
    fn go_on(self: &Arc<Self>, round: &mut Round) {
        let now = now_ms();
        let next = round.session.upcoming(now, AHEAD + 1);
        round.step = match next.first() {
            None => Step::Done {
                later: round.session.later(),
            },
            Some(id) => match round.ready.get(id).cloned() {
                Some(ready) => self.show(round, &ready, now),
                None => Step::Loading,
            },
        };
        if matches!(round.step, Step::Done { .. })
            && !round.medals_checked
            && !round.answers.is_empty()
            && !self.practice()
            && round.decks.as_ref().is_none_or(|d| d.rules.medals)
            && let Some(today) = round.today
        {
            round.medals_checked = true;
            let t = tally(&round.answers);
            let day = today.day;
            let study = Arc::downgrade(self);
            self.desk.write_later(move |store| {
                let earned = store
                    .quietly(|act| {
                        let streak = today::streaks(act, day)?.0;
                        medals::evaluate_after_round(act, day, streak, t)
                    })
                    .unwrap_or_default();
                if !earned.is_empty()
                    && let Some(study) = study.upgrade()
                {
                    study.round().new_medals = earned;
                    (study.changed)();
                }
            });
        }
        let today_day = round.today.map(|t| t.day);
        for id in next {
            if !round.ready.contains_key(&id) && round.asked.insert(id) {
                self.fetch(id, today_day);
            }
        }
    }

    fn show(&self, round: &mut Round, ready: &Ready, now: i64) -> Step {
        round.turn += 1;
        round.since = now;
        round.writing = 0;
        match self.choices(round, ready, now) {
            Ok(choices) => Step::Card(Arc::new(Shown {
                turn: round.turn,
                redrawn: 0,
                card: ready.card.clone(),
                word: ready.word.clone(),
                lang: ready.lang,
                drawn: ready.drawn.clone(),
                tags: ready.note.tags.clone(),
                kind: ready.note.kind,
                source: ready.note.source.clone(),
                fresh_sentence: ready.fresh_sentence.clone(),
                choices,
            })),
            Err(e) => Step::Failed(e.to_string()),
        }
    }

    fn choices(&self, round: &mut Round, ready: &Ready, now: i64) -> Result<Option<[Choice; 4]>> {
        let (Some(decks), Some(models), Some(today)) = (&round.decks, &round.models, round.today)
        else {
            return Ok(None);
        };
        if self.practice() {
            return Ok(None);
        }
        let model = models.of(ready.lang);
        let today = Today { now, ..today };
        schedule::choices(decks, model, &ready.card, &today).map(Some)
    }

    fn ready(&self, db: &Connection, id: i64, today_day: Option<i32>) -> Result<Option<Ready>> {
        let decks = Decks::read(db)?;
        Ready::read(db, &self.desk, &decks, id, today_day)
    }

    fn fetch(self: &Arc<Self>, id: i64, today_day: Option<i32>) {
        let study = Arc::downgrade(self);
        self.desk.read_later(move |db| {
            let Some(study) = study.upgrade() else {
                return;
            };
            // Reading and drawing may take milliseconds: not with the round
            // locked, the screen asks for it.
            let ready = study.ready(db, id, today_day);
            let mut round = study.round();
            round.asked.remove(&id);
            match ready {
                Ok(Some(ready)) => {
                    round.ready.entry(id).or_insert_with(|| Arc::new(ready));
                }
                // Deleted meanwhile, or unreadable: the others go on.
                Ok(None) => _ = round.session.remove(id),
                Err(e) => {
                    round.session.remove(id);
                    round.problem = Some(e.to_string());
                }
            }
            if matches!(round.step, Step::Loading) {
                study.go_on(&mut round);
            }
            drop(round);
            (study.changed)();
        });
    }

    /// Reads a card anew whose note was changed.
    fn fetch_again(self: &Arc<Self>, id: i64) {
        let study = Arc::downgrade(self);
        self.desk.read_later(move |db| {
            let Some(study) = study.upgrade() else {
                return;
            };
            let ready = study.ready(db, id, None);
            let mut round = study.round();
            let shown = matches!(&round.step, Step::Card(s) if s.card.id == id);
            match ready {
                Ok(Some(mut ready)) if shown || round.ready.contains_key(&id) => {
                    // An answer to it may still be on its way to the disk.
                    if let Some(here) = round.ready.get(&id) {
                        ready.card = here.card.clone();
                    }
                    round.put_in_place(Arc::new(ready));
                }
                // It has no question any more.
                Ok(None) => {
                    round.session.remove(id);
                    round.ready.remove(&id);
                    if shown {
                        round.step = Step::Loading;
                        study.go_on(&mut round);
                    }
                }
                _ => {}
            }
            drop(round);
            (study.changed)();
        });
    }

    pub fn view(&self) -> View {
        let round = self.round();
        let left = round.session.free(now_ms());
        let done = round.answers.len() as f32;
        View {
            step: round.step.clone(),
            left,
            part: match done + left.all() as f32 {
                0.0 => 1.0,
                all => done / all,
            },
            left_ms: round.pace.map(|p| u64::from(p) * u64::from(left.all())),
            undo: round.past.back().map(|p| p.label),
            practice: self.practice(),
            tally: tally(&round.answers),
            problem: round.problem.clone(),
            leech: round.leech.as_ref().map(|l| l.0.clone()),
            new_medals: round.new_medals.clone(),
        }
    }

    /// What comes next, so that its pictures can be read: each card once
    /// before it is shown.
    pub fn ahead(&self) -> Vec<Arc<Drawn>> {
        let mut round = self.round();
        let next = round.session.upcoming(now_ms(), AHEAD + 1);
        let mut out = vec![];
        for id in next.iter().skip(1) {
            if let Some(ready) = round.ready.get(id).cloned()
                && round.told.insert(*id)
            {
                out.push(ready.drawn.clone());
            }
        }
        if let Some(shown) = next.first() {
            round.told.remove(shown);
        }
        out
    }

    /// 1 Again to 4 Easy.
    pub fn answer(self: &Arc<Self>, rating: u8) {
        self.answer_at(rating, now_ms());
    }

    pub(crate) fn answer_at(self: &Arc<Self>, rating: u8, now: i64) {
        let mut round = self.round();
        let round = &mut *round;
        let Some((shown, ready)) = round.shown() else {
            return;
        };
        let Some(mut today) = round.today else {
            return;
        };
        // Recompute FSRS-7 choices at the actual answer timestamp `now` so
        // elapsed_days matches `Model::replay` and sub-day intervals never
        // drift past `today.end` with `due_day == today.day` (Rule 9).
        let mut choices = shown.choices;
        let new_day = now >= today.end;
        if new_day && let Some(decks) = &round.decks {
            today = self.desk.today_at(now, &decks.rules);
            round.today = Some(today);
        }
        let late = (now - round.since).max(0);
        let due_at_crosses_day = choices.is_some_and(|ch| {
            ch.iter()
                .filter_map(|c| c.due_at)
                .any(|at| at.saturating_add(late) >= today.end)
        });
        if !self.practice() && (new_day || due_at_crosses_day || late >= 60_000) {
            choices = self.choices(round, &ready, now).unwrap_or(choices);
        }
        let took = (now - round.since - round.writing).clamp(0, LONGEST_LOOK);
        let today = Today { now, ..today };
        let (before, mut known, mut result);
        (known, result) = (false, None);
        let change = if let Some(choices) = choices {
            let answer = schedule::answer(&shown.card, &choices, rating, took as u32, &today);
            let Ok((after, review)) = answer else {
                return;
            };
            let was = &shown.card;
            known = rating > 1 && after.due_at.is_none() && {
                was.due_day.is_none() || matches!(was.phase, Phase::Learning(_))
            };
            // Cards that were chosen all come.
            let chosen = matches!(self.what, What::Cards(_));
            let apart = !chosen && round.decks.as_ref().is_some_and(|d| d.apart(after.deck));
            before = round.session.answered(&after, apart);
            if after.due_at.is_some() {
                let again = Ready {
                    card: after.clone(),
                    lang: ready.lang,
                    drawn: ready.drawn.clone(),
                    note: ready.note.clone(),
                    word: ready.word.clone(),
                    fresh_sentence: ready.fresh_sentence.clone(),
                };
                round.ready.insert(after.id, Arc::new(again));
            } else {
                round.ready.remove(&after.id);
            }
            if was.lapses < LEECH && after.lapses >= LEECH {
                let lang = ready.note.lang.or_else(|| {
                    round
                        .decks
                        .as_ref()
                        .and_then(|d| d.path(after.deck).find_map(|dk| dk.lang))
                });
                let cur_sent = ready
                    .fresh_sentence
                    .as_ref()
                    .map(|f| f.sentence.as_str())
                    .or_else(|| ready.note.source.as_ref().map(|s| s.sentence.as_str()))
                    .unwrap_or("");
                let alternatives = lang
                    .map(|l| self.desk.find_fresh_sentences(l, &ready.word, cur_sent, 8))
                    .unwrap_or_default();
                let leech = Leech {
                    card: after.id,
                    note: after.note,
                    word: ready.word.clone(),
                    forgotten: after.lapses,
                    more_sentences: alternatives.len() as u32,
                };
                round.leech = Some((leech, ready.clone(), alternatives));
            }
            result = Some(after.clone());
            Change::Answer(Box::new((after, review)))
        } else {
            before = if rating == 1 {
                round.session.later_again(&shown.card)
            } else {
                round.session.remove(shown.card.id)
            };
            Change::Practice(Review {
                id: id_at(now),
                card: shown.card.id,
                day: today.day,
                how: How::Practice,
                rating,
                took_ms: took as u32,
                days_before: shown.card.days,
                days_after: shown.card.days,
                due_day: shown.card.due_day,
            })
        };
        round.answers.push(Answered {
            card: shown.card.id,
            note: shown.card.note,
            rating,
            took: took as u32,
            known,
        });
        round.did(change, ready, Some(before), result);
        self.save();
        if new_day && !self.practice() {
            // What is due since then comes in.
            round.past.clear();
            round.step = Step::Loading;
            self.begin();
        } else {
            self.go_on(round);
        }
    }

    /// Not shown again until the user says so.
    pub fn pause(self: &Arc<Self>) {
        self.put_away(|_| Change::Pause);
    }
    pub fn pause_until_tomorrow(self: &Arc<Self>) {
        self.put_away(|today| Change::Hide(today.day + 1));
    }
    pub fn delete(self: &Arc<Self>) {
        self.put_away(|_| Change::Delete);
    }

    fn put_away(self: &Arc<Self>, change: impl FnOnce(&Today) -> Change) {
        let mut round = self.round();
        let round = &mut *round;
        let (Some((shown, ready)), Some(today)) = (round.shown(), round.today) else {
            return;
        };
        let before = round.session.remove(shown.card.id);
        round.ready.remove(&shown.card.id);
        round.did(change(&today), ready, Some(before), None);
        self.save();
        self.go_on(round);
    }

    /// The user has read the hint about a card that won't stick.
    pub fn leech_seen(&self) {
        self.round().leech = None;
    }

    /// Shows another sentence from the user's books for the leech card (in
    /// memory only — the card itself stays unchanged) and brings it back to
    /// view if it is still in the round.
    pub fn show_another_sentence(self: &Arc<Self>) -> bool {
        {
            let mut guard = self.round();
            let round = &mut *guard;
            let Some((leech, ready, mut alts)) = round.leech.take() else {
                return false;
            };
            if alts.is_empty() {
                return false;
            }
            let pick = alts.remove(0);
            let mut drawn = (*ready.drawn).clone();
            fresh::apply_to_drawn(&mut drawn, &pick.sentence, &ready.word);
            let after = round.past.iter().rev().find_map(|p| {
                let card = p.after.as_ref()?;
                (card.id == leech.card).then(|| card.clone())
            });
            let updated = Arc::new(Ready {
                card: after.unwrap_or_else(|| ready.card.clone()),
                lang: ready.lang,
                drawn: Arc::new(drawn),
                note: ready.note.clone(),
                word: ready.word.clone(),
                fresh_sentence: Some(pick),
            });
            round.ready.insert(leech.card, updated.clone());
            if round.shown().is_some_and(|s| s.0.card.id == leech.card) {
                round.put_in_place(updated);
            }
        }
        (self.changed)();
        true
    }

    /// Pauses that card, wherever it is by now.
    pub fn pause_leech(self: &Arc<Self>) {
        let mut round = self.round();
        let round = &mut *round;
        let Some((leech, ready, _)) = round.leech.take() else {
            return;
        };
        let shown = round.shown().is_some_and(|s| s.0.card.id == leech.card);
        // The card as it is after the answer.
        let after = round.past.iter().rev().find_map(|p| {
            let card = p.after.as_ref()?;
            (card.id == leech.card).then(|| card.clone())
        });
        let ready = Arc::new(Ready {
            card: after.unwrap_or_else(|| ready.card.clone()),
            lang: ready.lang,
            note: ready.note.clone(),
            drawn: ready.drawn.clone(),
            word: ready.word.clone(),
            fresh_sentence: ready.fresh_sentence.clone(),
        });
        let before = round.session.remove(leech.card);
        round.ready.remove(&leech.card);
        round.did(Change::Pause, ready, Some(before), None);
        if let Some(past) = round.past.back_mut() {
            past.aside = !shown;
        }
        self.save();
        if shown || matches!(round.step, Step::Done { .. }) {
            self.go_on(round);
        }
    }

    /// 0: none.
    pub fn flag(self: &Arc<Self>, flag: u8) {
        self.mark(Change::Flag(flag), |card, _| card.flag = flag);
    }
    pub fn tag(self: &Arc<Self>, tags: Vec<String>) {
        self.mark(Change::Tags(tags.clone()), |_, note| note.tags = tags);
    }

    /// Saves the fields of the card on the screen. It is drawn anew as soon
    /// as they are on the disk, and stays the same card on the same side.
    pub fn edit(self: &Arc<Self>, draft: Draft) {
        if draft.note != self.round().shown().map(|s| s.1.note.id) {
            return;
        }
        let tags = crate::edit::tags(&draft.tags);
        self.mark(Change::Edit(Arc::new(draft)), |_, note| note.tags = tags);
        // Writing isn't remembering: it would spoil the measured time.
        let mut round = self.round();
        round.writing = now_ms() - round.since;
    }

    /// Converts the active card's note to another card type, preserving history,
    /// and redraws it in place once written.
    pub fn convert_kind(self: &Arc<Self>, own: crate::own::Own) {
        self.mark(Change::Kind(own), |_, note| note.kind = own.id());
    }

    /// What a note type shows was changed: draws the cards anew.
    pub fn draw_again(self: &Arc<Self>) {
        let ready: Vec<i64> = self.round().ready.keys().copied().collect();
        for id in ready {
            self.fetch_again(id);
        }
    }

    fn mark(self: &Arc<Self>, change: Change, f: impl FnOnce(&mut Card, &mut Note)) {
        let mut round = self.round();
        let round = &mut *round;
        let Some((_, ready)) = round.shown() else {
            return;
        };
        let (mut card, mut note) = (ready.card.clone(), ready.note.clone());
        f(&mut card, &mut note);
        let after = Arc::new(Ready {
            card,
            lang: ready.lang,
            note,
            drawn: ready.drawn.clone(),
            word: ready.word.clone(),
            fresh_sentence: ready.fresh_sentence.clone(),
        });
        round.did(change, ready, None, None);
        round.put_in_place(after);
        self.save();
    }

    /// Takes back the last change, also from the finish screen.
    pub fn undo(self: &Arc<Self>) -> Option<&'static str> {
        let mut round = self.round();
        let round = &mut *round;
        let past = round.past.pop_back()?;
        let card = past.ready.card.clone();
        if past.answered {
            round.answers.pop();
            round.leech = None;
        }
        let work = Work::Undo(past.key, past.ready.clone());
        round.work.push_back(work);
        self.save();
        let Some(before) = past.before else {
            round.put_in_place(past.ready);
            return Some(past.label);
        };
        round.session.back(before, card.id);
        round.ready.insert(card.id, past.ready);
        if past.aside
            && let Some((shown, _)) = round.shown()
        {
            // The card on the screen stays there.
            round.session.first = Some(shown.card.id);
            return Some(past.label);
        }
        self.go_on(round);
        Some(past.label)
    }

    /// Goes on when a card has come back, see [`Step::Done`].
    pub fn go_on_later(self: &Arc<Self>) {
        let mut round = self.round();
        if matches!(round.step, Step::Done { .. }) {
            self.go_on(&mut round);
        }
    }

    /// Tries again to save what could not be saved.
    pub fn save(self: &Arc<Self>) {
        // Keeps the round until its last answer is written.
        let study = self.clone();
        self.desk.write_later(move |store| {
            let told = study.write(store);
            if told {
                (study.changed)();
            }
        });
    }

    /// Whether there is something new to say.
    fn write(self: &Arc<Self>, store: &mut Store) -> bool {
        loop {
            // Kept in the list until it is on the disk.
            let work = match self.round().work.front() {
                Some(Work::Do(key, card, change)) => Work::Do(*key, *card, change.clone()),
                Some(Work::Undo(key, card)) => Work::Undo(*key, card.clone()),
                None => break,
            };
            let done = match &work {
                Work::Do(key, card, change) => self.save_one(store, *key, *card, change),
                Work::Undo(key, ready) => self.undo_one(store, *key, &ready.card),
            };
            // A note is read again after it was changed.
            let note = match &work {
                Work::Do(_, card, Change::Edit(draft)) => draft.note.map(|n| (n, *card)),
                Work::Do(_, card, Change::Kind(_)) => {
                    let round = self.round();
                    round.ready.get(card).map(|r| (r.note.id, *card))
                }
                Work::Undo(_, ready) => Some((ready.note.id, ready.card.id)),
                Work::Do(..) => None,
            };
            let mut round = self.round();
            if let Err(e) = done {
                round.problem = Some(format!("Not saved yet: {e}"));
                return true;
            }
            round.work.pop_front();
            if let Some((note, card)) = note {
                let others = |r: &Arc<Ready>| r.note.id == note && r.card.id != card;
                let others: Vec<i64> = round
                    .ready
                    .values()
                    .filter(|r| others(r))
                    .map(|r| r.card.id)
                    .collect();
                drop(round);
                for id in others.into_iter().chain([card]) {
                    self.fetch_again(id);
                }
            }
        }
        self.round().problem.take().is_some()
    }

    fn save_one(&self, store: &mut Store, key: u64, card: i64, change: &Change) -> Result<()> {
        store.act(change.label(), |act| change.save(act, card))?;
        if let Some(action) = store.undoable()? {
            let mut steps = self.steps.lock().unwrap_or_else(PoisonError::into_inner);
            steps.insert(key, action.step);
        }
        Ok(())
    }

    fn undo_one(&self, store: &mut Store, key: u64, before: &Card) -> Result<()> {
        let mut steps = self.steps.lock().unwrap_or_else(PoisonError::into_inner);
        let step = steps.get(&key).copied();
        let last = store.undoable()?.map(|a| a.step);
        if step.is_some() && step == last {
            store.undo()?;
            steps.remove(&key);
            return Ok(());
        }
        // If sync dropped this undo step because remote changes touched its rows,
        // never overwrite the synced state with a stale in-memory snapshot.
        let still_valid = match step {
            Some(s) => store
                .prepare_cached("SELECT 1 FROM undo WHERE step=?1")?
                .exists([s])?,
            None => false,
        };
        steps.remove(&key);
        if !still_valid {
            return Ok(());
        }
        // Something else was done locally since, elsewhere. Only revert if the
        // card's note still exists (avoids FK errors after an out-of-order Delete).
        store.act("Undo", |act| {
            let note_exists = act
                .prepare_cached("SELECT 1 FROM notes WHERE id=?1")?
                .exists([before.note])?;
            if !note_exists {
                return Ok(());
            }
            if let Some(step) = step {
                let min_day: Option<i32> = act
                    .prepare_cached(
                        "SELECT min(r.day) FROM reviews r
                         WHERE r.id IN (SELECT id FROM undo_reviews WHERE step=?1 AND fresh)",
                    )?
                    .query_row([step], |r| r.get(0))
                    .optional()?
                    .flatten();
                let sql = "DELETE FROM reviews WHERE id IN
                           (SELECT id FROM undo_reviews WHERE step=?1 AND fresh)";
                act.execute(sql, [step])?;
                if let Some(day) = min_day {
                    crate::today::recount(act, day)?;
                }
            }
            act.put_card(before)
        })
    }
}
