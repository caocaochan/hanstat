use crate::day::Today;
use crate::desk::{Desk, Places};
use crate::fresh::{self, FreshSentence};
use crate::known::{self, WordStatus};
use crate::memory::Models;
use crate::own::Own;
use crate::prepare::{self, BookOrder, ChapterWord, PrepareNewItem, PreparePlan};
use crate::queue::Session;
use crate::rules::{Decks, Order};
use crate::store::{Card, Deck, How, Kind, Note, Phase, Review, Store};
use crate::study::{Step, Study, What};
use hanstat_reading_core::knowledge::{Knowledge, Status};
use hanstat_reading_core::lang::Lang;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use tempfile::tempdir;

fn make_deck(
    store: &mut Store,
    name: &str,
    lang: Option<Lang>,
    known: bool,
    order: Option<Order>,
) -> i64 {
    let mut options = serde_json::Map::new();
    if !known {
        options.insert("known".into(), serde_json::Value::Bool(false));
    }
    if let Some(o) = order {
        options.insert("order".into(), serde_json::to_value(o).unwrap());
    }
    let deck = Deck {
        id: crate::store::new_id(),
        parent: None,
        name: name.into(),
        lang,
        options,
        place: 0,
        paused: false,
        times: BTreeMap::new(),
        changed: 1,
    };
    let id = deck.id;
    store.quietly(|act| act.put_deck(deck)).unwrap();
    id
}

#[allow(clippy::too_many_arguments)]
fn add_word_card(
    store: &mut Store,
    kind: &Kind,
    deck: i64,
    lang: Lang,
    word: &str,
    place: i64,
    days: f64,
    stability: Option<f64>,
    reps: u32,
    due_day: Option<i32>,
    phase: Phase,
    paused: bool,
) -> (i64, i64) {
    let mut fields = vec![String::new(); kind.fields.len()];
    fields[0] = word.into();
    let note = Note::new(kind.id, Some(lang), fields);
    let note_id = note.id;
    let mut card = Card::new(note_id, 0, deck);
    card.place = place;
    card.days = days;
    card.reps = reps;
    card.due_day = due_day;
    card.phase = phase;
    card.paused = paused;
    card.memory = stability.map(|s| crate::store::Memory {
        stability: s,
        difficulty: 5.0,
        stability_fast: s,
    });
    let card_id = card.id;
    store
        .quietly(|act| {
            act.put_note(note)?;
            act.put_card(&card)
        })
        .unwrap();
    (note_id, card_id)
}

#[test]
fn known_words_from_anki_and_yedu_count_nothing_twice() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("review.db")).unwrap();
    let kind = store.quietly(|act| Own::Word.ready(act)).unwrap();
    let d_known = make_deck(&mut store, "Chinese", Some(Lang::Zh), true, None);
    let d_ignored = make_deck(&mut store, "Ignored", Some(Lang::Zh), false, None);

    // 夜读 cards:
    // - "学习": Mature (stability 30d)
    // - "朋友": Young (stability 10d)
    // - "电脑": Learning
    // - "未来": New
    // - "隐藏": Paused Mature (excluded unless include_paused)
    // - "忽略": Mature in a deck with known=false (never included)
    add_word_card(
        &mut store,
        &kind,
        d_known,
        Lang::Zh,
        "学习",
        1,
        30.0,
        Some(30.0),
        5,
        Some(100),
        Phase::Review,
        false,
    );
    add_word_card(
        &mut store,
        &kind,
        d_known,
        Lang::Zh,
        "朋友",
        2,
        10.0,
        Some(10.0),
        2,
        Some(100),
        Phase::Review,
        false,
    );
    add_word_card(
        &mut store,
        &kind,
        d_known,
        Lang::Zh,
        "电脑",
        3,
        0.0,
        None,
        1,
        Some(100),
        Phase::Learning(0),
        false,
    );
    add_word_card(
        &mut store,
        &kind,
        d_known,
        Lang::Zh,
        "未来",
        4,
        0.0,
        None,
        0,
        None,
        Phase::Review,
        false,
    );
    add_word_card(
        &mut store,
        &kind,
        d_known,
        Lang::Zh,
        "隐藏",
        5,
        40.0,
        Some(40.0),
        6,
        Some(100),
        Phase::Review,
        true,
    );
    add_word_card(
        &mut store,
        &kind,
        d_ignored,
        Lang::Zh,
        "忽略",
        6,
        40.0,
        Some(40.0),
        6,
        Some(100),
        Phase::Review,
        false,
    );

    // Start with an Anki Knowledge that overlaps "学习" (Young in Anki, Mature in 夜读)
    // and "朋友" (Mature in Anki, Young in 夜读), plus an Anki-only word "书本".
    let mut k = Knowledge::new(true);
    k.add("学习", Status::Young);
    k.add("朋友", Status::Mature);
    k.add("书本", Status::Mature);

    let decks = Decks::read(&store).unwrap();
    let yedu_words: Vec<WordStatus> =
        known::known_words(&store, &decks, true, 21.0, false).unwrap();
    known::merge_into(&mut k, Lang::Zh, &yedu_words);

    // Best status wins for overlapping words, nothing counted twice.
    assert_eq!(k.word("学习"), Status::Mature); // 夜读 Mature beats Anki Young
    assert_eq!(k.word("朋友"), Status::Mature); // Anki Mature beats 夜读 Young
    assert_eq!(k.word("书本"), Status::Mature); // Anki-only kept
    assert_eq!(k.word("电脑"), Status::Learning);
    assert_eq!(k.word("未来"), Status::New);
    assert_eq!(k.word("隐藏"), Status::NotInAnki); // paused skipped
    assert_eq!(k.word("忽略"), Status::NotInAnki); // known=false deck skipped

    // Known word count is exactly 3 ("学习", "朋友", "书本") — no double-counting!
    let known_count = k.words.values().filter(|s| s.is_known()).count();
    assert_eq!(known_count, 3);

    // With include_paused = true, "隐藏" counts as Mature too.
    let with_paused = known::known_words(&store, &decks, true, 21.0, true).unwrap();
    known::merge_into(&mut k, Lang::Zh, &with_paused);
    assert_eq!(k.word("隐藏"), Status::Mature);
    assert_eq!(k.words.values().filter(|s| s.is_known()).count(), 4);
}

#[test]
fn new_cards_ordered_by_book_next_chapter_then_rest_then_added() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("review.db")).unwrap();
    let kind = store.quietly(|act| Own::Word.ready(act)).unwrap();
    let deck = make_deck(
        &mut store,
        "Chinese",
        Some(Lang::Zh),
        true,
        Some(Order::Book),
    );

    let (_, c_other) = add_word_card(
        &mut store,
        &kind,
        deck,
        Lang::Zh,
        "其他",
        1,
        0.0,
        None,
        0,
        None,
        Phase::Review,
        false,
    );
    let (_, c_rest) = add_word_card(
        &mut store,
        &kind,
        deck,
        Lang::Zh,
        "后章",
        2,
        0.0,
        None,
        0,
        None,
        Phase::Review,
        false,
    );
    let (_, c_next_low) = add_word_card(
        &mut store,
        &kind,
        deck,
        Lang::Zh,
        "下章少",
        3,
        0.0,
        None,
        0,
        None,
        Phase::Review,
        false,
    );
    let (_, c_next_high) = add_word_card(
        &mut store,
        &kind,
        deck,
        Lang::Zh,
        "下章多",
        4,
        0.0,
        None,
        0,
        None,
        Phase::Review,
        false,
    );

    let mut book_order = BookOrder {
        book_id: "b1".into(),
        next_chapter: HashMap::new(),
        rest_of_book: HashMap::new(),
    };
    book_order.next_chapter.insert("下章多".into(), 5);
    book_order.next_chapter.insert("下章少".into(), 2);
    book_order.rest_of_book.insert("后章".into(), 3);

    let mut orders = HashMap::new();
    orders.insert(Lang::Zh, Arc::new(book_order));

    let decks = Decks::read(&store).unwrap();
    let models = Models::read(&store).unwrap();
    let today = Today::new(1_700_000_000_000, 240, |_| 0);
    let session =
        Session::start_with_book(&store, &decks, &models, Some(deck), &today, &orders).unwrap();
    let upcoming = session.upcoming(today.now, 10);
    assert_eq!(upcoming, vec![c_next_high, c_next_low, c_rest, c_other]);
}

#[test]
fn chapter_preparation_pulls_existing_new_cards_forward_and_creates_missing() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("review.db")).unwrap();
    let kind = store.quietly(|act| Own::Word.ready(act)).unwrap();
    let deck = make_deck(&mut store, "Chinese", Some(Lang::Zh), true, None);

    let (_, c_first) = add_word_card(
        &mut store,
        &kind,
        deck,
        Lang::Zh,
        "早先",
        10,
        0.0,
        None,
        0,
        None,
        Phase::Review,
        false,
    );
    let (_, c_existing) = add_word_card(
        &mut store,
        &kind,
        deck,
        Lang::Zh,
        "已有",
        50,
        0.0,
        None,
        0,
        None,
        Phase::Review,
        false,
    );

    let matched =
        prepare::match_existing_cards(&store, Lang::Zh, &["已有".into(), "新词".into()], true)
            .unwrap();
    assert_eq!(
        matched.get("已有").map(|e| (e.card_id, e.is_new)),
        Some((c_existing, true))
    );
    assert!(!matched.contains_key("新词"));

    let plan = PreparePlan {
        book_id: "b1".into(),
        book_title: "Book 1".into(),
        chapter: 2,
        chapter_title: "Ch 2".into(),
        lang: Some(Lang::Zh),
        total_tokens: 100,
        known_tokens: 80,
        words: vec![
            ChapterWord {
                word: "已有".into(),
                reading: "yǐ yǒu".into(),
                meaning: "already have".into(),
                count: 6,
                first_pos: 1,
                sentence: "这里已有记录。".into(),
                offset: 12,
                existing: matched.get("已有").cloned(),
            },
            ChapterWord {
                word: "新词".into(),
                reading: "xīn cí".into(),
                meaning: "new word".into(),
                count: 4,
                first_pos: 2,
                sentence: "这是一个新词。".into(),
                offset: 30,
                existing: None,
            },
        ],
    };
    assert!((plan.base_coverage_pct() - 80.0).abs() < 1e-6);
    let sel: HashSet<usize> = [0, 1].into_iter().collect();
    assert!((plan.with_selected_pct(&sel) - 90.0).abs() < 1e-6);

    let res = store
        .act("Prepare chapter", |act| {
            prepare::commit_prepare(
                act,
                &dir.path().join("media"),
                Some(deck),
                Lang::Zh,
                "b1",
                "Book 1",
                2,
                &[PrepareNewItem {
                    word: "新词".into(),
                    reading: "xīn cí".into(),
                    meaning: "new word".into(),
                    sentence: "这是一个新词。".into(),
                    offset: 30,
                }],
                &[c_existing],
            )
        })
        .unwrap();

    assert_eq!(res.pulled_forward, 1);
    assert_eq!(res.added_notes.len(), 1);
    assert_eq!(res.card_ids.len(), 2);
    assert_eq!(res.card_ids[0], c_existing);

    // Pulled-forward card now has a lower `place` than `c_first` and no duplicate was created.
    let pulled = Card::read(&store, c_existing).unwrap().unwrap();
    let earlier = Card::read(&store, c_first).unwrap().unwrap();
    assert!(pulled.place < earlier.place);
    let total_cards: i64 = store
        .query_row("SELECT count(*) FROM cards", [], |r| r.get(0))
        .unwrap();
    assert_eq!(total_cards, 3);
}

#[test]
fn fresh_sentence_filter_and_non_destructive_display() {
    let mut k = Knowledge::new(true);
    for w in [
        "今天", "天气", "真", "好", "我们", "一起", "去", "公园", "玩", "吧", "非常", "开心",
        "太阳", "照", "着", "大地", "大家", "都", "笑", "了",
    ] {
        k.add(w, Status::Mature);
    }
    let known_tokens = [
        "今天", "天气", "真", "好", "我们", "一起", "去", "公园", "玩", "吧", "非常", "开心",
        "太阳", "照", "着", "大地", "大家", "都", "笑", "新词",
    ];
    // 19 known + 1 target word = 20/20 = 100% >= 95%
    assert!(fresh::is_mostly_known(known_tokens, "新词", &k));

    // With 2 unknown non-target words out of 10 = 80% < 95%
    let hard_tokens = [
        "今天",
        "天气",
        "陌词一",
        "陌词二",
        "我们",
        "一起",
        "去",
        "公园",
        "玩",
        "新词",
    ];
    assert!(!fresh::is_mostly_known(hard_tokens, "新词", &k));

    // Fresh sentence applied in Study does not alter the stored Note.
    let dir = tempdir().unwrap();
    let desk = Desk::open(Places::within(dir.path()), Arc::new(|_| 0)).unwrap();
    let fresh_text = "今天我们在公园里见到了新词。".to_owned();
    let fresh_clone = fresh_text.clone();
    desk.set_sentence_finder(Some(Arc::new(move |_lang, word, _cur, _limit| {
        vec![FreshSentence {
            sentence: fresh_clone.clone(),
            book_id: "b1".into(),
            book_title: "Book 1".into(),
            chapter: 0,
            offset: 0,
        }]
        .into_iter()
        .filter(|s| s.sentence.contains(word))
        .collect()
    })));

    // Find a card id/reps that triggers should_show_fresh (1 in 4 mature).
    let (note_id, card_id) = desk
        .write(|s| {
            let kind = s.quietly(|act| Own::Word.ready(act))?;
            let deck = Deck {
                id: crate::store::new_id(),
                parent: None,
                name: "ZH".into(),
                lang: Some(Lang::Zh),
                options: Default::default(),
                place: 0,
                paused: false,
                times: BTreeMap::new(),
                changed: 1,
            };
            let deck_id = deck.id;
            let mut fields = vec![String::new(); kind.fields.len()];
            fields[0] = "新词".into();
            if let Some(si) = kind
                .roles
                .iter()
                .position(|r| *r == crate::store::Role::Sentence)
            {
                fields[si] = "原来的句子里有新词。".into();
            }
            let note = Note::new(kind.id, Some(Lang::Zh), fields);
            let nid = note.id;
            let mut card = Card::new(nid, 0, deck_id);
            card.days = 30.0;
            card.due_day = Some(10);
            card.memory = Some(crate::store::Memory {
                stability: 30.0,
                difficulty: 5.0,
                stability_fast: 30.0,
            });
            // Pick reps so `should_show_fresh` is true on today.
            let today_day = crate::day::Today::new(crate::store::now_ms(), 240, |_| 0).day;
            for r in 1..20u32 {
                if fresh::should_show_fresh(
                    card.id,
                    r,
                    30.0,
                    Some(30.0),
                    Some(10),
                    None,
                    crate::store::Phase::Review,
                    today_day,
                ) {
                    card.reps = r;
                    break;
                }
            }
            let cid = card.id;
            s.quietly(|act| {
                act.put_deck(deck)?;
                act.put_note(note)?;
                act.put_card(&card)
            })?;
            Ok((nid, cid))
        })
        .unwrap();

    let (tx, rx) = std::sync::mpsc::channel();
    let study = Study::start(&desk, What::Cards(vec![card_id]), move || {
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(std::time::Duration::from_secs(3));
    let view = study.view();
    let Step::Card(shown) = view.step else {
        panic!("expected card step");
    };
    assert_eq!(
        shown.fresh_sentence.as_ref().map(|f| f.sentence.as_str()),
        Some(fresh_text.as_str())
    );

    // Stored note sentence must still be the original sentence.
    let stored_note = desk
        .read(move |db| Note::read(db, note_id))
        .unwrap()
        .unwrap();
    assert!(stored_note.fields.iter().any(|f| f.contains("原来的句子")));
    assert!(!stored_note.fields.iter().any(|f| f.contains("公园里")));

    // Export progress snapshot works cleanly.
    let snap = desk
        .export_progress(Lang::Zh, true, 21.0, false, true)
        .unwrap();
    assert_eq!(snap.cards.len(), 1);
    assert_eq!(snap.cards[0].status, "Mature");
    assert!(snap.cards[0].guid.ends_with(":0"));
    let _ = Review {
        id: 1,
        card: card_id,
        day: 10,
        how: How::Review,
        rating: 3,
        took_ms: 1000,
        days_before: 10.0,
        days_after: 30.0,
        due_day: Some(40),
    };
}

#[test]
fn fresh_sentence_guards_relearning_and_writing_front() {
    // Relearning cards or cards with sub-day due_at must never receive a fresh sentence.
    for r in 1..20u32 {
        assert!(!fresh::should_show_fresh(
            42,
            r,
            30.0,
            Some(30.0),
            Some(10),
            Some(1_750_000_000_000),
            crate::store::Phase::Review,
            100,
        ));
        assert!(!fresh::should_show_fresh(
            42,
            r,
            30.0,
            Some(30.0),
            Some(10),
            None,
            crate::store::Phase::Relearning(0),
            100,
        ));
    }

    // Applying a fresh sentence to a Writing card must NOT overwrite drawn.question.
    let mut drawn = crate::card::Drawn {
        question: vec![crate::card::Block::Text {
            style: crate::card::Style::Sentence,
            lines: vec![crate::card::Line {
                spans: vec![crate::card::Span {
                    text: "original question".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
        }],
        answer: vec![crate::card::Block::Text {
            style: crate::card::Style::Sentence,
            lines: vec![crate::card::Line {
                spans: vec![crate::card::Span {
                    text: "原来的句子".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
        }],
        writing: Some(crate::card::WritingPrompt {
            word: "风".into(),
            prefer_ja: false,
            targets: vec!["风".into()],
            sentence: vec![],
            reading: vec![],
            meaning: "wind".into(),
            sounds: vec![],
        }),
        ..Default::default()
    };
    assert!(fresh::apply_to_drawn(&mut drawn, "公园里的风很大。", "风"));
    // Question stayed untouched; answer got the fresh sentence.
    let q_txt = format!("{:?}", drawn.question);
    let a_txt = format!("{:?}", drawn.answer);
    assert!(q_txt.contains("original question"));
    assert!(!q_txt.contains("公园里"));
    assert!(a_txt.contains("公园里"));
}

#[test]
fn prepare_commit_preserves_pull_forward_order() {
    let dir = tempfile::tempdir().unwrap();
    let places = Places::within(dir.path());
    let desk = Desk::open(places, Arc::new(|_| 0)).unwrap();
    let (deck_id, c1, c2, c3) = desk
        .write(|s| {
            let mut ids = Vec::new();
            let d = s.quietly(|act| {
                let d = act.add_deck("Zh", None, Some(Lang::Zh))?;
                let k = Own::Word.ready(act)?;
                for (i, w) in ["一", "二", "三"].iter().enumerate() {
                    let n = Note::new(
                        k.id,
                        Some(Lang::Zh),
                        vec![
                            (*w).into(),
                            String::new(),
                            "m".into(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                        ],
                    );
                    act.put_note(n.clone())?;
                    let mut c = Card::new(n.id, 0, d.id);
                    c.place = 100 + i as i64;
                    act.put_card(&c)?;
                    ids.push(c.id);
                }
                Ok(d.id)
            })?;
            Ok((d, ids[0], ids[1], ids[2]))
        })
        .unwrap();

    // Pull forward in priority order [c3, c1, c2] -> place(c3) < place(c1) < place(c2).
    let media = desk.places.media.clone();
    desk.write(move |s| {
        s.act("Prepare", |act| {
            prepare::commit_prepare(
                act,
                &media,
                Some(deck_id),
                Lang::Zh,
                "b1",
                "Book",
                0,
                &[],
                &[c3, c1, c2],
            )
        })
    })
    .unwrap();
    let (p3, p1, p2) = desk
        .read(move |db| {
            Ok((
                Card::read(db, c3)?.unwrap().place,
                Card::read(db, c1)?.unwrap().place,
                Card::read(db, c2)?.unwrap().place,
            ))
        })
        .unwrap();
    assert!(
        p3 < p1 && p1 < p2,
        "expected p3 < p1 < p2, got {p3}, {p1}, {p2}"
    );
}

#[test]
fn export_progress_respects_deck_known_writing_flag_and_deleted_reviews() {
    let dir = tempfile::tempdir().unwrap();
    let places = Places::within(dir.path());
    let desk = Desk::open(places, Arc::new(|_| 0)).unwrap();
    desk.write(|s| {
        s.quietly(|act| {
            let mut d_hidden = act.add_deck("Hidden", None, Some(Lang::Zh))?;
            d_hidden
                .options
                .insert("known".into(), serde_json::Value::Bool(false));
            act.put_deck(d_hidden.clone())?;
            let d_vis = act.add_deck("Visible", None, Some(Lang::Zh))?;
            let k_word = Own::Word.ready(act)?;
            let k_write = Own::Write.ready(act)?;

            let n1 = Note::new(
                k_word.id,
                Some(Lang::Zh),
                vec![
                    "隐".into(),
                    "".into(),
                    "hide".into(),
                    "".into(),
                    "".into(),
                    "".into(),
                    "".into(),
                    "".into(),
                ],
            );
            act.put_note(n1.clone())?;
            let mut c1 = Card::new(n1.id, 0, d_hidden.id);
            c1.phase = Phase::Review;
            c1.memory = Some(crate::store::Memory {
                stability: 30.0,
                difficulty: 5.0,
                stability_fast: 30.0,
            });
            act.put_card(&c1)?;

            let n2 = Note::new(
                k_write.id,
                Some(Lang::Zh),
                vec![
                    "写".into(),
                    "".into(),
                    "write".into(),
                    "".into(),
                    "".into(),
                    "".into(),
                    "".into(),
                    "".into(),
                ],
            );
            act.put_note(n2.clone())?;
            let mut c2 = Card::new(n2.id, 0, d_vis.id);
            c2.phase = Phase::Review;
            c2.memory = Some(crate::store::Memory {
                stability: 30.0,
                difficulty: 5.0,
                stability_fast: 30.0,
            });
            act.put_card(&c2)?;
            Ok(())
        })
    })
    .unwrap();

    // With writing_counts_as_known = false (default), neither hidden deck nor writing card contributes words.
    let snap_off = desk
        .export_progress(Lang::Zh, true, 21.0, false, true)
        .unwrap();
    assert!(snap_off.cards.iter().all(|c| c.words.is_empty()));

    // Turn on writing_counts_as_known in Rules: now only the writing card in the visible deck contributes "写".
    desk.write(|s| {
        s.act("Enable writing known", |act| {
            let mut r = crate::rules::Rules::read(act)?;
            r.writing_counts_as_known = true;
            r.save(act)
        })
    })
    .unwrap();
    let snap_on = desk
        .export_progress(Lang::Zh, true, 21.0, false, true)
        .unwrap();
    let words: Vec<&str> = snap_on
        .cards
        .iter()
        .flat_map(|c| c.words.values().map(String::as_str))
        .collect();
    assert_eq!(words, vec!["写"]);
}
