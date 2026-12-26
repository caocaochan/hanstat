//! What a window for writing a card does, on the desktop as on the phone:
//! the draft with its undo, the other kinds of cards and the picture that is
//! drawn on.

use super::covers::Drawing;
use super::{Draft, Field, Medium, field, make_gap};
use crate::make::{DeckName, words_deck_name};
use crate::media::Stored;
use crate::own::Own;
use crate::store::Role;
use hanstat_reading_core::lang::Lang;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

/// Stands for the tags where fields are counted.
pub const TAGS: usize = usize::MAX;

/// Letters typed within this time are undone together.
const JOINED: Duration = Duration::from_millis(900);

/// Where a picture or a sound goes.
#[derive(Clone, Debug, Default)]
pub struct To {
    /// The field with the cursor, which may send it to a better one.
    pub focus: Option<usize>,
    /// This field and no other.
    pub field: Option<usize>,
    /// Takes the place of this one.
    pub instead: Option<String>,
}

pub struct Editing {
    pub draft: Draft,
    pub drawing: Option<Drawing>,
    /// As it was opened.
    start: Draft,
    /// What was written for the other kinds of cards.
    others: HashMap<Own, Draft>,
    past: Vec<Draft>,
    future: Vec<Draft>,
    typed: Option<(usize, Instant)>,
    /// Closing once more throws away what was written.
    armed: bool,
}

impl Editing {
    pub fn new(draft: Draft) -> Self {
        let mut out = Self {
            start: draft.clone(),
            draft,
            drawing: None,
            others: HashMap::new(),
            past: vec![],
            future: vec![],
            typed: None,
            armed: false,
        };
        out.begin();
        out
    }

    fn begin(&mut self) {
        self.start = self.draft.clone();
        (self.past, self.future, self.typed) = (vec![], vec![], None);
        self.armed = false;
        self.drawing = None;
        self.draw_on_picture();
    }

    pub fn is_new(&self) -> bool {
        self.draft.note.is_none()
    }

    /// What an empty field says.
    pub fn hint(&self, at: usize) -> &'static str {
        let field = &self.draft.fields[at];
        let must = match self.draft.own {
            Some(Own::Word | Own::Write) => field.role == Role::Word,
            Some(Own::Sides) => field.role != Role::Notes,
            Some(Own::Gaps) => field.role == Role::Sentence,
            _ => false,
        };
        match (self.is_new(), must) {
            (true, true) => "",
            (true, false) => "Optional",
            (false, _) => "Empty",
        }
    }

    /// The dictionaries can fill in the rest.
    pub fn can_fill(&self) -> bool {
        self.is_new() && matches!(self.draft.own, Some(Own::Word | Own::Write))
    }

    // -------------------------------------------------------- changing

    /// Before a change that can be undone.
    pub fn keep(&mut self) {
        self.past.push(self.draft.clone());
        if self.past.len() > 200 {
            self.past.remove(0);
        }
        self.future.clear();
        self.typed = None;
        self.armed = false;
    }

    /// `at` is a field, or [`TAGS`].
    pub fn typed(&mut self, at: usize, text: &str) {
        let goes_on = |(i, when): (usize, Instant)| i == at && when.elapsed() < JOINED;
        if !self.typed.is_some_and(goes_on) {
            self.keep();
        }
        self.typed = Some((at, Instant::now()));
        self.armed = false;
        if at == TAGS {
            text.clone_into(&mut self.draft.tags);
        } else if let Some(field) = self.draft.fields.get_mut(at) {
            text.clone_into(&mut field.text);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    /// Undoes the last change, or without `back` does it again.
    pub fn step(&mut self, back: bool) -> bool {
        let from = if back {
            &mut self.past
        } else {
            &mut self.future
        };
        let Some(mut to) = from.pop() else {
            return false;
        };
        std::mem::swap(&mut self.draft, &mut to);
        // The deck and the switches aren't part of it.
        (self.draft.deck, self.draft.lang) = (to.deck, to.lang);
        (self.draft.reverse, self.draft.typed) = (to.reverse, to.typed);
        if back {
            self.future.push(to);
        } else {
            self.past.push(to);
        }
        self.typed = None;
        self.draw_on_picture();
        true
    }

    pub fn picture(&self) -> Option<&Medium> {
        let field = self.draft.field(Role::Picture)?;
        field.media.iter().find(|m| !m.sound && m.file.is_some())
    }

    /// The picture with covered parts, when there is one.
    fn draw_on_picture(&mut self) {
        let wide = self.picture().map(|p| match (p.width, p.height) {
            (0, _) | (_, 0) => 4.0 / 3.0,
            (w, h) => w as f32 / h as f32,
        });
        let Some((covers, wide)) = self.draft.covers.clone().zip(wide) else {
            self.drawing = None;
            return;
        };
        if self.drawing.as_ref().is_none_or(|d| d.wide() != wide) {
            let covers = self.drawing.as_ref().map_or(covers, Drawing::field);
            self.drawing = Some(Drawing::new(&covers, wide));
        }
    }

    pub fn draw(&mut self, f: impl FnOnce(&mut Drawing)) -> bool {
        self.drawing.as_mut().map(f).is_some_and(|()| {
            self.armed = false;
            true
        })
    }

    /// Whether an existing note can be switched to another card type in the editor.
    pub fn can_change_kind(&self) -> bool {
        self.is_new() || self.draft.covers.is_none()
    }

    /// Another kind of card, with what both have. Works for new cards and
    /// existing text cards (preserving the note id so saving converts in place).
    pub fn change_kind(&mut self, own: Own) -> bool {
        if self.draft.own == Some(own) {
            return false;
        }
        if !self.is_new() && !crate::own::TEXT_KINDS.contains(&own) {
            return false;
        }
        let was = self.draft.own;
        let (note, deck, lang) = (self.draft.note, self.draft.deck, self.draft.lang);
        let next = self.others.remove(&own);
        let mut next = next.unwrap_or_else(|| Draft::new(own, deck, lang));
        (next.note, next.deck, next.lang) = (note, deck, lang);
        next.tags.clone_from(&self.draft.tags);
        next.source.clone_from(&self.draft.source);
        for f in &mut next.fields {
            let same = self.draft.fields.iter().find(|o| o.role == f.role);
            let empty = f.text.is_empty() && f.media.is_empty();
            if let Some(same) = same.filter(|_| empty) {
                f.text.clone_from(&same.text);
                f.media.clone_from(&same.media);
                f.html.clone_from(&same.html);
            }
        }
        // Smart bridge when converting an existing note to/from Cloze in the editor.
        if !self.is_new()
            && own == Own::Gaps
            && let Some(text_f) = next.fields.iter_mut().find(|f| f.role == Role::Sentence)
        {
            let word = self.draft.field(Role::Word).map_or("", |f| f.text.as_str());
            if crate::card::cloze::numbers(&text_f.text).is_empty() {
                text_f.text = super::wrap_cloze_word(&text_f.text, word);
            }
        } else if !self.is_new()
            && self.draft.cloze
            && let Some(sent_text) = self.draft.field(Role::Sentence).map(|f| f.text.clone())
        {
            if let Some(word_f) = next.fields.iter_mut().find(|f| f.role == Role::Word)
                && word_f.text.trim().is_empty()
            {
                word_f.text = super::first_cloze_answer(&sent_text)
                    .unwrap_or_else(|| crate::search::cloze(&sent_text));
            }
            if let Some(sent_f) = next.fields.iter_mut().find(|f| f.role == Role::Sentence) {
                sent_f.text = crate::search::cloze(&sent_text);
            }
        }
        self.draft.covers = self.written().covers;
        let prev = std::mem::replace(&mut self.draft, next);
        if let Some(was) = was {
            self.others.insert(was, prev);
        }
        if self.is_new() {
            self.begin();
        } else {
            // Keep `self.start` as the originally opened note so `changed()` stays true.
            (self.past, self.future, self.typed) = (vec![], vec![], None);
            self.armed = false;
            self.drawing = None;
            self.draw_on_picture();
        }
        true
    }

    pub fn choose_deck(&mut self, deck: Option<i64>, decks: &[DeckName]) {
        self.draft.deck = deck;
        let of = |d: &&DeckName| Some(d.id) == deck;
        self.draft.lang = decks.iter().find(of).and_then(|d| d.lang);
    }

    pub fn deck_label(&self, decks: &[DeckName]) -> String {
        self.deck_label_with_plus(decks, &std::collections::BTreeMap::new())
    }

    /// Like [`Self::deck_label`], also honouring `Rules::plus_decks` when no
    /// explicit deck has been chosen yet (M11.6).
    pub fn deck_label_with_plus(
        &self,
        decks: &[DeckName],
        plus_decks: &std::collections::BTreeMap<String, i64>,
    ) -> String {
        let of = |d: &&DeckName| Some(d.id) == self.draft.deck;
        match decks.iter().find(of) {
            Some(d) => d.path.clone(),
            None => {
                let lang = self
                    .draft
                    .lang
                    .or_else(|| super::guess(&self.draft.title()));
                if let Some(l) = lang
                    && let Some(&chosen_id) = plus_decks.get(l.tag())
                    && let Some(d) = decks.iter().find(|d| d.id == chosen_id)
                {
                    return d.path.clone();
                }
                words_deck_name(lang)
            }
        }
    }

    /// The language to look the word up in.
    pub fn word_lang(&self) -> Option<Lang> {
        super::word_lang(&self.draft.title(), self.draft.lang)
    }

    /// Files that [`crate::media::take`] stored.
    pub fn give(&mut self, files: &[(String, Stored)], to: &To, dir: &Path) {
        if files.is_empty() {
            return;
        }
        self.keep();
        for (name, stored) in files {
            let sound = field::is_sound(name);
            let Some(at) = to.field.or_else(|| self.draft.takes(to.focus, sound)) else {
                continue;
            };
            let Some(field) = self.draft.fields.get_mut(at) else {
                continue;
            };
            if let Some(instead) = &to.instead {
                field.media.retain(|m| m.name != *instead);
            }
            // Parts are covered on one picture only.
            let one = self.draft.covers.is_some() && !sound && field.role == Role::Picture;
            self.draft.give(at, name, stored, dir, one);
        }
        self.draw_on_picture();
    }

    pub fn remove(&mut self, at: usize, name: &str) {
        self.keep();
        if let Some(f) = self.draft.fields.get_mut(at) {
            f.media.retain(|m| m.name != name);
        }
        self.draw_on_picture();
    }

    /// The field in which gaps are made, if `last` had the cursor last.
    pub fn gap_field(&self, last: Option<usize>) -> Option<usize> {
        let of = |f: &Field| f.role == Role::Sentence;
        let own = self.draft.fields.iter().position(of);
        let last = last.filter(|&l| self.draft.own.is_none() && l < self.draft.fields.len());
        last.or(own)
    }

    /// Makes these bytes a gap. Where the cursor goes, or what is wrong.
    pub fn gap(
        &mut self,
        at: usize,
        from: usize,
        to: usize,
        same: bool,
    ) -> Result<usize, &'static str> {
        if from == to {
            return Err("Select the words to ask for first");
        }
        let (text, cursor) = make_gap(&self.draft.fields[at].text, from, to, same);
        self.keep();
        self.draft.fields[at].text = text;
        Ok(cursor)
    }

    /// Gaps can be made here.
    pub fn has_gaps(&self) -> bool {
        match self.draft.own {
            Some(own) => own == Own::Gaps,
            None => self.draft.cloze && self.draft.covers.is_none(),
        }
    }

    /// A translation is asked for once there is a sentence.
    pub fn hides(&self, at: usize) -> bool {
        let field = &self.draft.fields[at];
        let sentence = self.draft.field(Role::Sentence);
        self.can_fill()
            && field.role == Role::Translation
            && field.text.is_empty()
            && field.media.is_empty()
            && sentence.is_some_and(|s| s.text.trim().is_empty())
    }

    // ------------------------------------------------ saving and leaving

    /// The draft with what is covered on the picture.
    pub fn written(&self) -> Draft {
        let mut draft = self.draft.clone();
        if let Some(d) = &self.drawing {
            draft.covers = Some(d.field());
        }
        draft
    }

    pub fn changed(&self) -> bool {
        let now = self.written();
        now.fields != self.start.fields
            || now.covers.as_deref().unwrap_or("") != self.covers_at_start()
            || !self.is_new() && now != self.start
    }

    fn covers_at_start(&self) -> String {
        // Written anew, as numbers may be spelled in another way.
        let covers = self.start.covers.as_deref().unwrap_or("");
        match &self.drawing {
            Some(d) => Drawing::new(covers, d.wide()).field(),
            None => covers.to_owned(),
        }
    }

    /// Whether the window may close. It asks once if something would be lost.
    pub fn leave(&mut self) -> Result<(), &'static str> {
        if self.armed || !self.changed() {
            return Ok(());
        }
        self.armed = true;
        Err(if self.is_new() {
            "This card isn't added yet. Close again to discard it."
        } else {
            "Your changes aren't saved. Close again to discard them."
        })
    }

    /// After a new card was added: one more of the same kind.
    pub fn next_card(&mut self, last: &Draft, decks: &[DeckName]) {
        let own = last.own.unwrap_or(Own::Word);
        self.draft = Draft {
            tags: last.tags.clone(),
            reverse: last.reverse,
            typed: last.typed,
            ..Draft::new(own, last.deck, None)
        };
        self.others.clear();
        self.begin();
        if last.deck.is_some() {
            self.choose_deck(last.deck, decks);
        }
    }
}

/// What is said once a card is in its deck.
pub fn added(draft: &Draft, cards: usize) -> String {
    let title: String = draft.title().chars().take(30).collect();
    match (title.as_str(), cards) {
        ("", 1) => "Card added".into(),
        ("", n) => format!("{n} cards added"),
        (t, 1) => format!("Added “{t}”"),
        (t, n) => format!("Added “{t}”, {n} cards"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_written_is_not_lost_by_accident() {
        let mut e = Editing::new(Draft::new(Own::Word, None, None));
        assert!(e.can_fill() && e.leave().is_ok());
        let translation = e
            .draft
            .fields
            .iter()
            .position(|f| f.role == Role::Translation);
        assert!(e.hides(translation.unwrap()));
        let at = |e: &Editing, r| e.draft.fields.iter().position(|f| f.role == r).unwrap();
        let (word, sentence) = (at(&e, Role::Word), at(&e, Role::Sentence));
        e.typed(word, "忘");
        e.typed(word, "忘掉");
        e.typed(sentence, "忘掉一件事。");
        assert!(!e.hides(translation.unwrap()));
        assert_eq!(e.deck_label(&[]), "中文 · Words from books");
        // The other kind takes over what both have, and going back finds the rest.
        assert!(e.change_kind(Own::Gaps) && !e.change_kind(Own::Gaps));
        let gaps = e.gap_field(None).unwrap();
        assert_eq!(e.draft.fields[gaps].text, "忘掉一件事。");
        assert!(e.gap(gaps, 0, 0, false).is_err());
        assert_eq!(e.gap(gaps, 0, 6, false), Ok(14));
        assert_eq!(e.draft.fields[gaps].text, "{{c1::忘掉}}一件事。");
        assert!(e.step(true) && !e.step(true) && e.step(false));
        assert!(e.leave().is_err() && e.leave().is_ok());
        assert!(e.change_kind(Own::Word));
        assert_eq!(e.draft.fields[word].text, "忘掉");
        // The next one is of the same kind.
        let last = e.written();
        assert_eq!(added(&last, 2), "Added “忘掉”, 2 cards");
        e.next_card(&last, &[]);
        assert!(!e.changed() && !e.can_undo() && e.draft.own == Some(Own::Word));
    }
}
