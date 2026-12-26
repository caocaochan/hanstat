use hanstat_reading_core::anki_template::{AnkiCardData, AnkiGlossEntry};
use hanstat_reading_core::lang::Lang;
use hanstat_review::Store;
use hanstat_review::browse::Change;
use hanstat_review::card::{self, Place, PromptPiece};
use hanstat_review::day::Today;
use hanstat_review::edit::{self, Draft, window::Editing};
use hanstat_review::known::known_words;
use hanstat_review::make::{self, Word};
use hanstat_review::own::{ALL, Own};
use hanstat_review::rules::{Decks, Rules};
use hanstat_review::store::{Card, Kind, Note, Phase, Role};
use hanstat_review::strokes::{StrokeLibrary, StrokeOutcome, WritingPad, writing_targets};
use tempfile::tempdir;

#[test]
fn own_ids_are_stable_and_distinct() {
    let mut ids: Vec<i64> = ALL.into_iter().map(Own::id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 5);
    assert_eq!(Own::of(Own::Write.id()), Some(Own::Write));
    // Existing IDs must remain strictly ordered as originally defined.
    assert!(Own::Word.id() < Own::Sides.id());
    assert!(Own::Sides.id() < Own::Gaps.id());
    assert!(Own::Gaps.id() < Own::Picture.id());
    assert!(Own::Picture.id() < Own::Write.id());
}

#[test]
fn writing_targets_handle_chinese_and_japanese_kanji_vs_kana() {
    let zh: Vec<char> = writing_targets("忘掉", false)
        .into_iter()
        .map(|(_, c)| c)
        .collect();
    assert_eq!(zh, vec!['忘', '掉']);

    let ja_verb: Vec<char> = writing_targets("食べる", true)
        .into_iter()
        .map(|(_, c)| c)
        .collect();
    assert_eq!(ja_verb, vec!['食']);

    let ja_adj: Vec<char> = writing_targets("新しい", true)
        .into_iter()
        .map(|(_, c)| c)
        .collect();
    assert_eq!(ja_adj, vec!['新']);

    let ja_kana: Vec<char> = writing_targets("ありがとう", true)
        .into_iter()
        .map(|(_, c)| c)
        .collect();
    assert_eq!(ja_kana, vec!['あ', 'り', 'が', 'と', 'う']);
}

#[test]
fn writing_card_draws_clozed_sentence_kanji_only_and_masked_meaning() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("review.db")).unwrap();

    // Chinese multi-char writing card
    let zh_note_id = store
        .act("Add zh writing", |act| {
            let mut d = Draft::new(Own::Write, None, Some(Lang::Zh));
            d.field_mut(Role::Word).unwrap().text = "忘掉".into();
            d.field_mut(Role::Reading).unwrap().text = "wàngdiào".into();
            d.field_mut(Role::Meaning).unwrap().text = "to forget (忘掉 something)".into();
            d.field_mut(Role::Sentence).unwrap().text = "一口下去，忘掉一件烦心事。".into();
            make::add(act, &d).map(|w| w.note)
        })
        .unwrap();

    let zh_note = Note::read(&store, zh_note_id).unwrap().unwrap();
    let zh_kind = Kind::read(&store, zh_note.kind).unwrap().unwrap();
    let zh_drawn =
        card::draw(&store, dir.path(), &zh_kind, &zh_note, 0, &Place::default()).unwrap();
    let prompt = zh_drawn.writing.as_ref().expect("writing prompt");
    assert_eq!(prompt.word, "忘掉");
    assert!(!prompt.prefer_ja);
    assert_eq!(prompt.targets, vec!["忘", "掉"]);
    assert_eq!(
        prompt.sentence,
        vec![
            PromptPiece::Text {
                text: "一口下去，".into()
            },
            PromptPiece::Slot {
                index: 0,
                ch: "忘".into()
            },
            PromptPiece::Slot {
                index: 1,
                ch: "掉".into()
            },
            PromptPiece::Text {
                text: "一件烦心事。".into()
            },
        ]
    );
    assert!(!prompt.reading.is_empty());
    assert!(!prompt.meaning.contains("忘掉"));
    assert!(prompt.meaning.contains("…"));

    // Japanese verb with okurigana + inflected sentence
    let ja_note_id = store
        .act("Add ja writing", |act| {
            let mut d = Draft::new(Own::Write, None, Some(Lang::Ja));
            d.field_mut(Role::Word).unwrap().text = "食べる".into();
            d.field_mut(Role::Reading).unwrap().text = "たべる".into();
            d.field_mut(Role::Meaning).unwrap().text = "to eat".into();
            d.field_mut(Role::Sentence).unwrap().text = "パンを食べます。".into();
            make::add(act, &d).map(|w| w.note)
        })
        .unwrap();

    let ja_note = Note::read(&store, ja_note_id).unwrap().unwrap();
    let ja_kind = Kind::read(&store, ja_note.kind).unwrap().unwrap();
    let ja_drawn =
        card::draw(&store, dir.path(), &ja_kind, &ja_note, 0, &Place::default()).unwrap();
    let ja_prompt = ja_drawn.writing.as_ref().expect("ja writing prompt");
    assert!(ja_prompt.prefer_ja);
    assert_eq!(ja_prompt.targets, vec!["食"]);
    assert_eq!(
        ja_prompt.sentence,
        vec![
            PromptPiece::Text {
                text: "パンを".into()
            },
            PromptPiece::Slot {
                index: 0,
                ch: "食".into()
            },
            PromptPiece::Text {
                text: "べます。".into()
            },
        ]
    );
}

#[test]
fn writing_pad_counts_hints_and_advances_slots() {
    let lib = StrokeLibrary::bundled();
    let mut pad = WritingPad::new_targets(vec!['一', '二'], lib, false);
    assert_eq!(pad.hints_used, 0);
    assert!(!pad.all_complete());

    // Manual hint increments once even if clicked twice for the same stroke.
    pad.show_next_stroke();
    assert_eq!(pad.hints_used, 1);
    pad.show_next_stroke();
    assert_eq!(pad.hints_used, 1);

    // Complete first character '一'
    let expected_first = pad.expected.as_ref().unwrap()[0].clone();
    assert_eq!(pad.submit(expected_first, true), StrokeOutcome::Matched);
    assert!(pad.is_complete());
    assert_eq!(pad.next_incomplete(), Some(1));

    // Switch to second character '二', miss twice -> auto-hint increments hints_used to 2.
    pad.select_char(1, lib, false);
    let wrong = vec![[512.0, 100.0], [512.0, 900.0]];
    assert!(matches!(
        pad.submit(wrong.clone(), true),
        StrokeOutcome::Missed { .. }
    ));
    assert_eq!(pad.hints_used, 1);
    assert!(matches!(
        pad.submit(wrong, true),
        StrokeOutcome::Missed { .. }
    ));
    assert_eq!(pad.hints_used, 2);

    // Clear does not wipe hints_used.
    pad.clear();
    assert_eq!(pad.hints_used, 2);
}

#[test]
fn writing_cards_known_status_respects_rule() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("review.db")).unwrap();

    let (word_card, write_card) = store
        .act("Add cards", |act| {
            let mut d1 = Draft::new(Own::Word, None, Some(Lang::Zh));
            d1.field_mut(Role::Word).unwrap().text = "学习".into();
            let w1 = make::add(act, &d1)?;

            let mut d2 = Draft::new(Own::Write, None, Some(Lang::Zh));
            d2.field_mut(Role::Word).unwrap().text = "练习".into();
            let w2 = make::add(act, &d2)?;
            Ok((w1.added[0], w2.added[0]))
        })
        .unwrap();

    // Mark both mature.
    store
        .act("Mature", |act| {
            for cid in [word_card, write_card] {
                let mut c = Card::read(act, cid)?.unwrap();
                c.due_day = Some(100);
                c.days = 30.0;
                c.reps = 5;
                c.phase = Phase::Review;
                act.put_card(&c)?;
            }
            Ok(())
        })
        .unwrap();

    // Default: writing_counts_as_known == false
    let decks = Decks::read(&store).unwrap();
    let words = known_words(&store, &decks, false, 21.0, false).unwrap();
    assert_eq!(words.len(), 1);
    assert_eq!(words[0].word, "学习");

    // Enabled: writing_counts_as_known == true
    store
        .act("Enable known", |act| {
            let mut r = Rules::read(act)?;
            r.writing_counts_as_known = true;
            r.save(act)
        })
        .unwrap();
    let decks = Decks::read(&store).unwrap();
    let words = known_words(&store, &decks, false, 21.0, false).unwrap();
    assert_eq!(words.len(), 2);
}

#[test]
fn draft_as_and_card_type_conversion_preserve_history_and_undo() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("review.db")).unwrap();

    let word = Word {
        data: AnkiCardData {
            lang: Lang::Zh,
            headword: "忘掉".into(),
            book_word: "忘掉".into(),
            reading: "wàngdiào".into(),
            book_title: "测试书".into(),
            cloze: make::cloze_around("一口下去，忘掉一件烦心事。", "忘掉"),
            glossaries: vec![AnkiGlossEntry {
                dict_title: "CC-CEDICT".into(),
                plain_lines: vec!["to forget".into()],
                ..Default::default()
            }],
            ..Default::default()
        },
        tags: vec!["test".into()],
        ..Default::default()
    };

    // Create Word, Write, Gaps, Sides drafts from the same popup word.
    let mut created_cards = Vec::new();
    store
        .act("Add all 4", |act| {
            for own in [Own::Word, Own::Write, Own::Gaps, Own::Sides] {
                let d = word.draft_as(own, dir.path());
                assert!(
                    d.missing().is_none(),
                    "draft missing for {own:?}: {:?}",
                    d.missing()
                );
                let w = make::add(act, &d)?;
                created_cards.push((own, w.note, w.added[0]));
            }
            Ok(())
        })
        .unwrap();

    // Give the Word card review history, then convert Word -> Write -> Gaps -> Word.
    let (word_note_id, word_card_id) = (created_cards[0].1, created_cards[0].2);
    store
        .act("Schedule", |act| {
            let mut c = Card::read(act, word_card_id)?.unwrap();
            c.due_day = Some(200);
            c.days = 14.0;
            c.reps = 4;
            c.lapses = 1;
            act.put_card(&c)
        })
        .unwrap();

    let today = Today::new(1_800_000_000_000, 240, |_| 0);
    store
        .act("Change to Write", |act| {
            Change::Kind(Own::Write).make(act, &[word_card_id], &today)
        })
        .unwrap();
    let n = Note::read(&store, word_note_id).unwrap().unwrap();
    let c = Card::read(&store, word_card_id).unwrap().unwrap();
    assert_eq!(n.kind, Own::Write.id());
    assert_eq!(c.reps, 4);
    assert_eq!(c.days, 14.0);
    assert_eq!(c.due_day, Some(200));

    // Undo restores Own::Word bit-for-bit.
    store.undo().unwrap();
    let n_back = Note::read(&store, word_note_id).unwrap().unwrap();
    assert_eq!(n_back.kind, Own::Word.id());

    // Convert through Edit window (Editing::change_kind on an existing note).
    let draft = Draft::open(&store, dir.path(), word_note_id).unwrap();
    let mut editing = Editing::new(draft);
    assert!(editing.can_change_kind());
    assert!(editing.change_kind(Own::Write));
    assert!(editing.changed());
    let edited = editing.written();
    edited.check(&store).unwrap();
    store
        .act("Save edited kind", |act| edited.write(act))
        .unwrap();
    let n2 = Note::read(&store, word_note_id).unwrap().unwrap();
    let c2 = Card::read(&store, word_card_id).unwrap().unwrap();
    assert_eq!(n2.kind, Own::Write.id());
    assert_eq!(c2.reps, 4);
    assert_eq!(c2.days, 14.0);
    assert_eq!(edit::cards(&Own::Write.kind(), &n2), vec![0]);
}

#[test]
fn per_language_plus_decks_route_cards_and_fallback_when_deleted() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("review.db")).unwrap();

    let (zh_deck, ja_deck) = store
        .act("Create custom decks", |act| {
            let zh = act.add_deck("Chinese Mining", None, Some(Lang::Zh))?.id;
            let ja = act.add_deck("Japanese Mining", None, Some(Lang::Ja))?.id;
            let mut rules = Rules::read(act)?;
            rules.set_plus_deck(Lang::Zh, Some(zh));
            rules.set_plus_deck(Lang::Ja, Some(ja));
            rules.save(act)?;
            Ok((zh, ja))
        })
        .unwrap();

    // Adding Chinese and Japanese drafts with deck=None routes each to its configured deck.
    let (zh_card, ja_card) = store
        .act("Add cards", |act| {
            let mut dz = Draft::new(Own::Word, None, Some(Lang::Zh));
            dz.field_mut(Role::Word).unwrap().text = "忘记".into();
            let wz = make::add(act, &dz)?;

            let mut dj = Draft::new(Own::Write, None, Some(Lang::Ja));
            dj.field_mut(Role::Word).unwrap().text = "食べる".into();
            let wj = make::add(act, &dj)?;
            Ok((wz.added[0], wj.added[0]))
        })
        .unwrap();

    assert_eq!(Card::read(&store, zh_card).unwrap().unwrap().deck, zh_deck);
    assert_eq!(Card::read(&store, ja_card).unwrap().unwrap().deck, ja_deck);

    // Deleting the configured Chinese deck falls back cleanly to the default deck without failing.
    let fallback_card = store
        .act("Delete custom deck and add", |act| {
            act.delete_deck(zh_deck, None)?;
            let mut dz2 = Draft::new(Own::Word, None, Some(Lang::Zh));
            dz2.field_mut(Role::Word).unwrap().text = "学习".into();
            make::add(act, &dz2).map(|w| w.added[0])
        })
        .unwrap();
    let fb = Card::read(&store, fallback_card).unwrap().unwrap();
    assert_ne!(fb.deck, zh_deck);
}

#[test]
fn writing_sentence_handles_html_bold_variants_separable_and_source_fallback() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("review.db")).unwrap();

    // 1. Traditional book sentence bolded while Word is Simplified.
    let trad_note_id = store
        .act("Add trad bold writing", |act| {
            let kind = Own::Write.ready(act)?;
            let mut fields = vec![String::new(); kind.fields.len()];
            fields[Own::Write.at("Word").unwrap()] = "中国".into();
            fields[Own::Write.at("Sentence").unwrap()] = "我住在<b>中國</b>。".into();
            let note = Note::new(kind.id, Some(Lang::Zh), fields);
            let id = note.id;
            act.put_note(note)?;
            Ok(id)
        })
        .unwrap();
    let n = Note::read(&store, trad_note_id).unwrap().unwrap();
    let k = Kind::read(&store, n.kind).unwrap().unwrap();
    let d = card::draw(&store, dir.path(), &k, &n, 0, &Place::default()).unwrap();
    assert_eq!(
        d.writing.as_ref().unwrap().sentence,
        vec![
            PromptPiece::Text {
                text: "我住在".into()
            },
            PromptPiece::Slot {
                index: 0,
                ch: "中".into()
            },
            PromptPiece::Slot {
                index: 1,
                ch: "国".into()
            },
            PromptPiece::Text { text: "。".into() },
        ]
    );

    // 2. Separable Chinese verb without HTML tags (结了婚).
    let sep_note_id = store
        .act("Add separable writing", |act| {
            let mut d = Draft::new(Own::Write, None, Some(Lang::Zh));
            d.field_mut(Role::Word).unwrap().text = "结婚".into();
            d.field_mut(Role::Sentence).unwrap().text = "他们昨天结了婚。".into();
            make::add(act, &d).map(|w| w.note)
        })
        .unwrap();
    let n = Note::read(&store, sep_note_id).unwrap().unwrap();
    let k = Kind::read(&store, n.kind).unwrap().unwrap();
    let d = card::draw(&store, dir.path(), &k, &n, 0, &Place::default()).unwrap();
    assert_eq!(
        d.writing.as_ref().unwrap().sentence,
        vec![
            PromptPiece::Text {
                text: "他们昨天".into()
            },
            PromptPiece::Slot {
                index: 0,
                ch: "结".into()
            },
            PromptPiece::Text { text: "了".into() },
            PromptPiece::Slot {
                index: 1,
                ch: "婚".into()
            },
            PromptPiece::Text { text: "。".into() },
        ]
    );

    // 3. Korean conjugated verb bolded from book mining (이다 -> <b>이었다</b>).
    let ko_note_id = store
        .act("Add ko bold writing", |act| {
            let kind = Own::Write.ready(act)?;
            let mut fields = vec![String::new(); kind.fields.len()];
            fields[Own::Write.at("Word").unwrap()] = "이다".into();
            fields[Own::Write.at("Sentence").unwrap()] = "옛날에 <b>이었다</b>.".into();
            let note = Note::new(kind.id, Some(Lang::Ko), fields);
            let id = note.id;
            act.put_note(note)?;
            Ok(id)
        })
        .unwrap();
    let n = Note::read(&store, ko_note_id).unwrap().unwrap();
    let k = Kind::read(&store, n.kind).unwrap().unwrap();
    let d = card::draw(&store, dir.path(), &k, &n, 0, &Place::default()).unwrap();
    assert_eq!(
        d.writing.as_ref().unwrap().sentence,
        vec![
            PromptPiece::Text {
                text: "옛날에 ".into()
            },
            PromptPiece::Slot {
                index: 0,
                ch: "이".into()
            },
            PromptPiece::Slot {
                index: 1,
                ch: "다".into()
            },
            PromptPiece::Text { text: ".".into() },
        ]
    );

    // 4. Empty Sentence field falls back to Note.source.sentence.
    let src_note_id = store
        .act("Add source fallback writing", |act| {
            let mut d = Draft::new(Own::Write, None, Some(Lang::Zh));
            d.field_mut(Role::Word).unwrap().text = "学校".into();
            d.source = Some(hanstat_review::store::Source {
                book: "b1".into(),
                chapter: 0,
                offset: 0,
                sentence: "我去学校了。".into(),
            });
            make::add(act, &d).map(|w| w.note)
        })
        .unwrap();
    let n = Note::read(&store, src_note_id).unwrap().unwrap();
    let k = Kind::read(&store, n.kind).unwrap().unwrap();
    let d = card::draw(&store, dir.path(), &k, &n, 0, &Place::default()).unwrap();
    assert_eq!(
        d.writing.as_ref().unwrap().sentence,
        vec![
            PromptPiece::Text {
                text: "我去".into()
            },
            PromptPiece::Slot {
                index: 0,
                ch: "学".into()
            },
            PromptPiece::Slot {
                index: 1,
                ch: "校".into()
            },
            PromptPiece::Text {
                text: "了。".into()
            },
        ]
    );
}
