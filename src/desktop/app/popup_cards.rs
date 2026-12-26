//! New flashcards from the popup, and where they go.

use super::*;
use crate::dict_popup::{CardPicture, CardPlace};
use hanstat_review::desk::Desk;
use hanstat_review::make::{Goes, Word, book_tags, headword};
use hanstat_review::store::Source;

/// A card that can be made.
#[derive(Clone)]
pub struct NewCard {
    pub data: AnkiCardData,
    pub chapter: Option<usize>,
    pub para: Option<usize>,
    pub picture: Option<CardPicture>,
    source: Option<Source>,
    tags: Vec<String>,
    /// Text the user marked, not a word: the back is still to be written.
    pub passage: bool,
    /// Only the word is known: the rest is looked up.
    pub look_up: bool,
}

impl NewCard {
    pub fn is_of(&self, word: &str, headword: &str) -> bool {
        self.data.book_word == word && self.data.headword == headword
    }
}

/// "Where should new Chinese cards go?"
pub struct AskGoes {
    pub card: NewCard,
    pub choice: Goes,
    /// Where it was asked for.
    pub at: Option<gpui::Point<gpui::Pixels>>,
}

/// The card(s) in a toast, with which they can be taken back.
#[derive(Clone)]
pub struct AddedCard {
    pub word: (Lang, String),
    pub notes: Vec<i64>,
    pub in_anki: bool,
}

/// What the + of a word does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardState {
    CanAdd,
    Adding,
    /// Opens this one.
    There(i64),
}

impl YeduApp {
    fn anki_is_set_up(&self, lang: Lang) -> bool {
        let anki = &self.dict_engine.config.anki;
        anki.enabled && anki.profile(lang).configured()
    }

    /// `None`: the user is asked.
    pub fn cards_go(&self, lang: Lang) -> Option<Goes> {
        let kept = self.store.settings.cards_go.get(lang.tag());
        let kept = kept.and_then(|t| Goes::from_tag(t));
        Goes::now(kept, self.store.settings.review, self.anki_is_set_up(lang))
    }

    pub fn set_cards_go(&mut self, lang: Lang, goes: Goes, cx: &mut Context<Self>) {
        let all = &mut self.store.settings.cards_go;
        all.insert(lang.tag().into(), goes.tag().into());
        let _ = self.store.settings.save();
        cx.notify();
    }

    pub fn card_state(&self, word: &str, headword: &str, lang: Lang) -> CardState {
        let of = if headword.is_empty() { word } else { headword };
        let key = (lang, of.to_owned());
        if self.review.adding.contains(&key) {
            return CardState::Adding;
        }
        match self.review.words.get(&key).and_then(|n| n.last()) {
            Some(note) => CardState::There(*note),
            None => CardState::CanAdd,
        }
    }

    /// Reads which of the words in the popup have a card.
    pub fn check_card_words(&mut self, items: &[AnkiCardData], lang: Lang, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let new = |d: &&AnkiCardData| {
            let key = (lang, headword(d).to_owned());
            !self.review.words.contains_key(&key)
        };
        let words = items.iter().filter(new);
        let words: Vec<(String, String)> = words
            .map(|d| (headword(d).to_owned(), d.book_word.clone()))
            .collect();
        if words.is_empty() {
            return;
        }
        let turn = self.review.words_turn;
        cx.spawn(async move |this, cx| {
            let read = async move {
                let each = words.into_iter().map(|(headword, word)| {
                    let mut both = vec![headword.clone()];
                    if !word.is_empty() && word != headword {
                        both.push(word);
                    }
                    let notes = desk.with_word(Some(lang), both).unwrap_or_default();
                    ((lang, headword), notes)
                });
                each.collect::<Vec<_>>()
            };
            let read = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |app, cx| {
                // Cards changed while it was read.
                if app.review.words_turn != turn {
                    return;
                }
                app.review.words.extend(read);
                app.notify_dict_popup(cx);
            });
        })
        .detach();
    }

    /// Cards were added, changed or deleted.
    pub fn card_words_changed(&mut self, cx: &mut Context<Self>) {
        self.review.words.clear();
        self.review.words_turn += 1;
        let shown = self.active_lookup.iter().chain(&self.popup_children);
        let shown: Vec<(Lang, Vec<AnkiCardData>)> = shown
            .map(|l| {
                let lang = self.popup_lang(l.lang);
                let of = |g| crate::dict_popup::anki_card_data_for_duplicate_check(g, lang);
                (lang, l.groups.iter().map(of).collect())
            })
            .collect();
        for (lang, items) in shown {
            self.check_card_words(&items, lang, cx);
        }
    }

    /// The card of a word, with the place it was found in.
    pub fn card_of(
        &self,
        data: AnkiCardData,
        chapter: Option<usize>,
        para: Option<usize>,
        byte: Option<usize>,
    ) -> NewCard {
        let place = chapter.map(|c| (c, para.unwrap_or(0)));
        let studied = self.card_text_shown();
        let comic = self.no_book_shown();
        let from = self.popup_source().filter(|_| !studied && place.is_some());
        let sentence = data.cloze.full().trim().to_owned();
        let source = from.as_ref().zip(place).and_then(|(from, (c, p))| {
            // In a comic: the page, and which bubble.
            let offset = if comic {
                p as u64
            } else {
                let open = self.store.open_book.as_ref()?;
                let chapter = open.chapters.get(c)?;
                u64::from(chapter.utf16_for_para_byte(p, byte.unwrap_or(0)))
            };
            Some(Source {
                book: from.id.clone(),
                chapter: c as u32,
                offset,
                sentence,
            })
        });
        let tags = from.map_or(vec![], |f| {
            let number = place.filter(|_| !comic).map(|(c, _)| c as u32);
            book_tags(&f.title, number)
        });
        NewCard {
            picture: self.found_picture(chapter, para),
            data,
            chapter,
            para,
            source,
            tags,
            passage: false,
            look_up: false,
        }
    }

    /// Makes it, or asks first where it goes.
    pub fn make_card(
        &mut self,
        card: NewCard,
        at: Option<gpui::Point<gpui::Pixels>>,
        cx: &mut Context<Self>,
    ) {
        match self.cards_go(card.data.lang) {
            Some(goes) => self.add_card(card, goes, cx),
            None => {
                self.review.ask = Some(AskGoes {
                    card,
                    choice: Goes::Yedu,
                    at,
                });
                self.notify_dict_popup(cx);
                cx.notify();
            }
        }
    }

    /// "Add card" in the question.
    pub fn answer_goes(&mut self, cx: &mut Context<Self>) {
        if let Some(ask) = self.review.ask.take() {
            self.set_cards_go(ask.card.data.lang, ask.choice, cx);
            self.add_card(ask.card, ask.choice, cx);
        }
    }

    pub fn close_goes(&mut self, cx: &mut Context<Self>) -> bool {
        let had = self.review.ask.take().is_some();
        if had {
            self.notify_dict_popup(cx);
            cx.notify();
        }
        had
    }

    /// Opens it in the window for new cards first.
    pub fn preview_card(&mut self, card: NewCard, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            self.push_toast(self.no_cards_yet(), cx);
            return;
        };
        if card.passage {
            let draft = hanstat_review::make::passage(&card.data, card.source, &card.tags);
            self.open_editor(desk, draft, cx);
            return;
        }
        let place = self.place_of(&card);
        let words = self.dict_engine.words();
        cx.spawn(async move |this, cx| {
            let of = desk.clone();
            let work = async move { word_of(&of, looked_up(card, &words), &place) };
            let (word, _) = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |app, cx| {
                let draft = word.draft(&desk.places.media);
                app.open_editor(desk, draft, cx);
            });
        })
        .detach();
    }

    fn no_cards_yet(&self) -> String {
        match &self.review.problem {
            Some(why) => format!("Your cards could not be opened: {why}"),
            None => "Your cards are still being opened".into(),
        }
    }

    fn place_of(&self, card: &NewCard) -> CardPlace {
        self.card_place(&card.data, card.chapter, card.para, card.picture.clone())
    }

    fn add_card(&mut self, card: NewCard, goes: Goes, cx: &mut Context<Self>) {
        if card.passage && goes.here() {
            self.preview_card(card.clone(), cx);
        }
        if goes == Goes::Anki || card.passage && goes.to_anki() {
            let NewCard {
                data,
                chapter,
                para,
                picture,
                ..
            } = card;
            self.anki_connect_add_lookup(data, chapter, para, picture, false, cx);
            return;
        }
        if card.passage {
            return;
        }
        let Some(desk) = self.review.desk.clone() else {
            self.push_toast(self.no_cards_yet(), cx);
            return;
        };
        let lang = card.data.lang;
        let name = headword(&card.data).to_owned();
        let key = (lang, name.clone());
        if !self.review.adding.insert(key.clone()) {
            return;
        }
        let place = self.place_of(&card);
        let plus_kinds = self
            .review
            .summary
            .as_ref()
            .map(|s| s.rules.effective_plus_kinds())
            .unwrap_or_else(|| vec![hanstat_review::own::Own::Word]);
        let hist_book_id = card
            .source
            .as_ref()
            .map(|s| s.book.clone())
            .unwrap_or_default();
        let hist_dict = card
            .data
            .glossaries
            .first()
            .filter(|_| !card.data.unlisted)
            .map(|g| g.dict_title.clone())
            .unwrap_or_default();
        self.notify_dict_popup(cx);
        let words = self.dict_engine.words();
        cx.spawn(async move |this, cx| {
            let both = vec![name.clone(), card.data.book_word.clone()];
            let work = async move {
                // From the list of saved words: the popup shows a ✓ then.
                let both = both.into_iter().filter(|w| !w.is_empty()).collect();
                if let Some(note) = desk.with_word(Some(lang), both)?.last() {
                    return Ok(Err(*note));
                }
                let card = looked_up(card, &words);
                let data = card.data.clone();
                let (word, missing) = word_of(&desk, card, &place);
                let drafts: Vec<_> = plus_kinds
                    .iter()
                    .map(|&own| word.draft_as(own, &desk.places.media))
                    .collect();
                let added = desk.add_many(drafts)?;
                let notes: Vec<i64> = added.into_iter().map(|w| w.note).collect();
                let anki = goes
                    .to_anki()
                    .then(|| add_to_anki_blocking(&data, &place, false));
                Ok::<_, hanstat_review::Error>(Ok((notes, anki, missing)))
            };
            let done = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |app, cx| {
                app.review.adding.remove(&key);
                match done {
                    Ok(Err(note)) => {
                        app.edit_card(note, cx);
                        app.push_toast(format!("“{name}” has a card already"), cx);
                    }
                    Ok(Ok((notes, anki, missing))) => {
                        let in_anki = matches!(anki, Some(Ok(_)));
                        if in_anki {
                            app.popup_anki_added.insert(key.clone());
                        }
                        let count_suffix = if notes.len() > 1 {
                            format!(" ({} cards)", notes.len())
                        } else {
                            String::new()
                        };
                        let mut said = match &anki {
                            Some(Ok(_)) => {
                                format!("Added “{name}”{count_suffix} to 夜读 and Anki")
                            }
                            _ => format!("Added “{name}”{count_suffix}"),
                        };
                        match anki {
                            Some(Err(e)) if e.to_ascii_lowercase().contains("duplicate") => {
                                said += ". It was in Anki already";
                            }
                            Some(Err(e)) => said += &format!(". Not in Anki: {e}"),
                            _ => {}
                        }
                        if let Some(why) = missing {
                            said += &format!(" ({why})");
                        }
                        app.push_toast_for(said, 6, None, cx);
                        if let Some(toast) = &mut app.toast {
                            toast.card = Some(AddedCard {
                                word: key.clone(),
                                notes: notes.clone(),
                                in_anki,
                            });
                        }
                        if !goes.to_anki()
                            && let Some(&first_note) = notes.first()
                        {
                            crate::review_link::record_yedu_card_history(
                                lang,
                                &name,
                                &hist_book_id,
                                first_note,
                                &hist_dict,
                            );
                        }
                        app.card_words_changed(cx);
                        app.review.words.insert(key, notes);
                        app.refresh_review(cx);
                        app.refresh_review_knowledge(cx);
                    }
                    Err(e) => app.push_toast(format!("Could not add “{name}”: {e}"), cx),
                }
                app.notify_dict_popup(cx);
            });
        })
        .detach();
    }

    /// "Undo" in the toast.
    pub fn undo_added_card(&mut self, added: AddedCard, cx: &mut Context<Self>) {
        self.toast = None;
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let work = async move { desk.take_back_many(added.notes) };
            let done = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |app, cx| {
                let word = &added.word.1;
                let said = match done {
                    Ok(_) if added.in_anki => {
                        format!("Took “{word}” back here. Its card in Anki stays")
                    }
                    Ok(_) => format!("Took “{word}” back"),
                    Err(e) => format!("Could not take “{word}” back: {e}"),
                };
                app.push_toast(said, cx);
                app.card_words_changed(cx);
                app.refresh_review(cx);
                app.refresh_review_knowledge(cx);
                app.sync_review_progress(cx);
                app.notify_dict_popup(cx);
            });
        })
        .detach();
    }
}

fn looked_up(mut card: NewCard, words: &crate::dict_popup::WordLookup) -> NewCard {
    if card.look_up {
        let lang = card.data.lang;
        let found = words.lookup(&card.data.headword, Some(lang));
        if let Some(group) = found.into_iter().find(|g| !g.entries.is_empty()) {
            let none = String::new;
            let data = crate::dict_popup::anki_card_data_from_group(
                &group,
                lang,
                none(),
                none(),
                vec![],
                Default::default(),
                none(),
            );
            hanstat_review::make::complete(&mut card.data, data);
        }
    }
    card
}

/// A file as it comes from a voice or a comic: its name, if it has one, and what is in it.
type Made = Result<Option<(Option<String>, Vec<u8>)>, String>;

/// With its files in the card folder, and what is missing.
fn word_of(desk: &Desk, card: NewCard, place: &CardPlace) -> (Word, Option<String>) {
    use crate::tts_engine::{resolve_card_native_sentence_audio, resolve_card_tts_audio};
    let ctx = &place.audio;
    let mut problem: Option<String> = None;
    let mut keep = |what: &str, file: Made| {
        let (name, bytes) = file
            .inspect_err(|e| problem = Some(format!("no {what}: {e}")))
            .ok()??;
        let taken = desk.take(name.as_deref(), bytes);
        taken
            .inspect_err(|e| problem = Some(format!("no {what}: {e}")))
            .ok()
    };
    let clip = |c: Option<crate::tts_engine::CardAudioClip>| {
        c.map(|c| (Some(c.media_name.clone()), c.bytes))
    };
    // Without a voice there is no sound, and nothing to say about it.
    let word = headword(&card.data).trim().to_owned();
    let word_audio = (!word.is_empty())
        .then(|| resolve_card_tts_audio(ctx, &word, false).map(clip))
        .and_then(|c| keep("word audio", c));
    let sentence = card.data.cloze.full();
    let sentence = sentence.trim();
    let sentence_audio = (!sentence.is_empty() && sentence != word)
        .then(|| match resolve_card_native_sentence_audio(ctx, sentence) {
            Ok(None) => resolve_card_tts_audio(ctx, sentence, true).map(clip),
            native => native.map(clip),
        })
        .and_then(|c| keep("sentence audio", c));
    let picture = card.picture.as_ref();
    let picture = picture
        .map(|p| p.jpeg().map(|j| Some((None, j.to_vec()))))
        .and_then(|c| keep("picture", c));
    let word = Word {
        data: card.data,
        source: card.source,
        picture,
        word_audio,
        sentence_audio,
        tags: card.tags,
    };
    (word, problem)
}
