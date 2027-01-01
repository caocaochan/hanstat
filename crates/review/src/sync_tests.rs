use crate::day::{DAY, Today};
use crate::desk::Places;
use crate::memory::Models;
use crate::own;
use crate::rules::{Decks, Rules};
use crate::schedule;
use crate::storage;
use crate::store::{Card, Deck, Note, Params, Review, Store, id_at, now_ms};
use crate::sync::{self, DEFAULT_REVIEWS_PER_PACK};
use hanstat_reading_core::lang::Lang;

fn seed_pair() -> (Store, Store, i64, i64, i64, i64, i64) {
    let mut a = Store::in_memory().unwrap();
    let (deck_id, note1_id, card1_id, card2_id, card4_id) = a
        .quietly(|act| {
            let deck = act.add_deck("Chinese", None, Some(Lang::Zh))?;
            let kind = own::Own::Word.ready(act)?;

            let mut n1 = Note::new(
                kind.id,
                Some(Lang::Zh),
                vec![
                    "太阳".into(),
                    "tài yáng".into(),
                    "sun".into(),
                    "太阳出来了".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            );
            n1.changed = 1_000;
            n1.times.insert("0".into(), 1_000);
            n1.times.insert("2".into(), 1_000);
            act.put_note(n1.clone())?;
            let mut c1 = Card::new(n1.id, 0, deck.id);
            c1.changed = 1_000;
            act.put_card(&c1)?;

            let mut n2 = Note::new(
                kind.id,
                Some(Lang::Zh),
                vec![
                    "月亮".into(),
                    "yuè liang".into(),
                    "moon".into(),
                    "月亮很圆".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            );
            n2.changed = 1_000;
            act.put_note(n2.clone())?;
            let mut c2 = Card::new(n2.id, 0, deck.id);
            c2.changed = 1_000;
            act.put_card(&c2)?;

            let mut n4 = Note::new(
                kind.id,
                Some(Lang::Zh),
                vec![
                    "星星".into(),
                    "xīng xing".into(),
                    "star".into(),
                    "满天星星".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            );
            n4.changed = 1_000;
            act.put_note(n4.clone())?;
            let mut c4 = Card::new(n4.id, 0, deck.id);
            c4.changed = 1_000;
            act.put_card(&c4)?;

            Ok((deck.id, n1.id, c1.id, c2.id, c4.id))
        })
        .unwrap();

    // Clone A into B via sync so both start from the exact same collection.
    let mut b = Store::in_memory().unwrap();
    let state = sync::export_state(&a, "dev-a").unwrap();
    sync::merge_state(&mut b, &state).unwrap();
    (a, b, deck_id, note1_id, card1_id, card2_id, card4_id)
}

fn answer_at(store: &mut Store, card_id: i64, rating: u8, at_ms: i64) -> Review {
    store
        .act("Answer", |act| {
            let decks = Decks::read(act)?;
            let models = Models::read(act)?;
            let card = Card::read(act, card_id)?.unwrap();
            let note = Note::read(act, card.note)?.unwrap();
            let today = Today::new(at_ms, decks.rules.day_starts, |_| 0);
            let choices = schedule::choices(&decks, models.of(note.lang), &card, &today)?;
            let (after, rev) = schedule::answer(&card, &choices, rating, 2500, &today)?;
            act.answer(&after, &rev)?;
            Ok(rev)
        })
        .unwrap()
}

fn sync_one_way(from: &Store, to: &mut Store, from_dev: &str) -> sync::MergeStats {
    let state = sync::export_state(from, from_dev).unwrap();
    let encoded_state = sync::encode_state(&state).unwrap();
    let decoded_state = sync::decode_state(&encoded_state).unwrap().0;

    let local_buckets = sync::review_buckets(to).unwrap();
    let remote_buckets = sync::review_buckets(from).unwrap();
    let diff = sync::diff_buckets(&remote_buckets, &local_buckets);
    let packs =
        sync::export_reviews_in_buckets(from, from_dev, &diff, DEFAULT_REVIEWS_PER_PACK).unwrap();
    let round_tripped: Vec<sync::ReviewPack> = packs
        .iter()
        .map(|p| {
            let enc = sync::encode_reviews(p).unwrap();
            sync::decode_reviews(&enc).unwrap().0
        })
        .collect();
    let refs: Vec<(Option<&str>, &sync::ReviewPack)> =
        round_tripped.iter().map(|p| (None, p)).collect();
    sync::merge_all(to, &[decoded_state], &refs).unwrap()
}

fn canonical_snapshot(store: &Store) -> (sync::StatePack, Vec<Review>) {
    let mut state = sync::export_state(store, "").unwrap();
    state.sent_at = 0;
    let mut q = store.prepare("SELECT * FROM reviews ORDER BY id").unwrap();
    let reviews: Vec<Review> = q
        .query_map([], Review::row)
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    (state, reviews)
}

#[test]
fn two_devices_study_offline_join_in_either_order_same_result() {
    let base_ms = 1_750_000_000_000_i64;

    let run = |a_first: bool| {
        let (mut a, mut b, deck_id, note1_id, card1_id, card2_id, card4_id) = seed_pair();

        // Offline work on Device A:
        // 1. Answer card 1 and card 2
        answer_at(&mut a, card1_id, 3, base_ms + 10_000);
        answer_at(&mut a, card2_id, 1, base_ms + 20_000);
        answer_at(&mut a, card2_id, 3, base_ms + 700_000);
        // 2. Edit field 0 of note 1 and set deck retention option
        a.quietly(|act| {
            let mut n = Note::read(act, note1_id)?.unwrap();
            n.fields[0] = "太阳 (revised)".into();
            n.times.insert("0".into(), 5_000);
            n.changed = 5_000;
            act.execute(
                "UPDATE notes SET fields=?2,times=?3,changed=?4 WHERE id=?1",
                rusqlite::params![
                    n.id,
                    serde_json::to_string(&n.fields)?,
                    serde_json::to_string(&n.times)?,
                    n.changed
                ],
            )?;
            let mut d = Deck::read(act, deck_id)?.unwrap();
            d.options
                .insert("retention".into(), serde_json::json!(0.88));
            d.times.insert("options.retention".into(), 5_000);
            d.changed = 5_000;
            act.execute(
                "UPDATE decks SET options=?2,times=?3,changed=?4 WHERE id=?1",
                rusqlite::params![
                    d.id,
                    serde_json::to_string(&d.options)?,
                    serde_json::to_string(&d.times)?,
                    d.changed
                ],
            )?;
            // 3. Delete card 4
            act.delete_cards(&[card4_id])?;
            // 4. Add a new card 3 with fixed deterministic id
            let kind_id = n.kind;
            let mut n3 = Note::new(
                kind_id,
                Some(Lang::Zh),
                vec![
                    "风".into(),
                    "fēng".into(),
                    "wind".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            );
            n3.id = id_at(base_ms + 1_000);
            n3.guid = "yedu-a-n3".into();
            n3.changed = base_ms + 1_000;
            act.put_note(n3.clone())?;
            let mut c3 = Card::new(n3.id, 0, deck_id);
            c3.id = id_at(base_ms + 1_001);
            c3.changed = base_ms + 1_001;
            act.put_card(&c3)?;
            Ok(())
        })
        .unwrap();

        // Offline work on Device B:
        // 1. Answer card 1 later offline (two devices studied the same card!)
        answer_at(&mut b, card1_id, 3, base_ms + DAY + 30_000);
        // 2. Edit field 2 (meaning) + tags on note 1 (different parts from A!)
        b.quietly(|act| {
            let mut n = Note::read(act, note1_id)?.unwrap();
            n.fields[2] = "the sun".into();
            n.tags = vec!["chapter-2".into()];
            n.times.insert("2".into(), 6_000);
            n.times.insert("tags".into(), 6_000);
            n.changed = 6_000;
            act.execute(
                "UPDATE notes SET fields=?2,tags=?3,times=?4,changed=?5 WHERE id=?1",
                rusqlite::params![
                    n.id,
                    serde_json::to_string(&n.fields)?,
                    n.tags.join(" "),
                    serde_json::to_string(&n.times)?,
                    n.changed
                ],
            )?;
            // 3. Rename deck
            let mut d = Deck::read(act, deck_id)?.unwrap();
            d.name = "Mandarin".into();
            d.times.insert("name".into(), 6_000);
            d.changed = 6_000;
            act.execute(
                "UPDATE decks SET name=?2,times=?3,changed=?4 WHERE id=?1",
                rusqlite::params![d.id, d.name, serde_json::to_string(&d.times)?, d.changed],
            )?;
            // 4. Fitted FSRS-7 parameters for zh
            let mut weights = fsrs::DEFAULT_PARAMETERS.to_vec();
            weights[0] = 0.25;
            act.put_params(&Params {
                lang: Some(Lang::Zh),
                weights,
                fitted: base_ms + 50_000,
                reviews: 120,
                before: 0.35,
                after: 0.31,
            })?;
            // 5. Add a new card 5 with fixed deterministic id
            let kind_id = n.kind;
            let mut n5 = Note::new(
                kind_id,
                Some(Lang::Zh),
                vec![
                    "雨".into(),
                    "yǔ".into(),
                    "rain".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            );
            n5.id = id_at(base_ms + 2_000);
            n5.guid = "yedu-b-n5".into();
            n5.changed = base_ms + 2_000;
            act.put_note(n5.clone())?;
            let mut c5 = Card::new(n5.id, 0, deck_id);
            c5.id = id_at(base_ms + 2_001);
            c5.changed = base_ms + 2_001;
            act.put_card(&c5)?;
            Ok(())
        })
        .unwrap();

        if a_first {
            sync_one_way(&b, &mut a, "dev-b");
            sync_one_way(&a, &mut b, "dev-a");
        } else {
            sync_one_way(&a, &mut b, "dev-a");
            sync_one_way(&b, &mut a, "dev-b");
        }

        // Both devices must converge to the exact same state.
        let snap_a = canonical_snapshot(&a);
        let snap_b = canonical_snapshot(&b);
        assert_eq!(snap_a.0, snap_b.0, "state mismatch between A and B");
        assert_eq!(snap_a.1, snap_b.1, "reviews mismatch between A and B");

        // Verify per-field merges and combined review replay:
        let merged_n1 = Note::read(&a, note1_id).unwrap().unwrap();
        assert_eq!(merged_n1.fields[0], "太阳 (revised)");
        assert_eq!(merged_n1.fields[2], "the sun");
        assert_eq!(merged_n1.tags, vec!["chapter-2"]);

        let merged_deck = Deck::read(&a, deck_id).unwrap().unwrap();
        assert_eq!(merged_deck.name, "Mandarin");
        assert_eq!(
            merged_deck.options.get("retention"),
            Some(&serde_json::json!(0.88))
        );

        let merged_c1 = Card::read(&a, card1_id).unwrap().unwrap();
        assert_eq!(merged_c1.reps, 2);
        assert!(merged_c1.memory.is_some());
        assert_eq!(Review::of_card(&a, card1_id).unwrap().len(), 2);

        // Card 4 deleted on both; cards 3 & 5 present on both.
        assert!(Card::read(&a, card4_id).unwrap().is_none());
        assert_eq!(Card::all(&a).unwrap().len(), 4);

        // Rules and params synced cleanly.
        let params = Params::read(&a, Some(Lang::Zh)).unwrap().unwrap();
        assert_eq!(params.weights[0], 0.25);

        (snap_a.0, snap_a.1)
    };

    let (state_ab, rev_ab) = run(true);
    let (state_ba, rev_ba) = run(false);
    // Compare normalized fields (ids of newly seeded rows differ between runs, so check counts & merged semantics).
    assert_eq!(state_ab.decks.len(), state_ba.decks.len());
    assert_eq!(state_ab.notes.len(), state_ba.notes.len());
    assert_eq!(state_ab.cards.len(), state_ba.cards.len());
    assert_eq!(rev_ab.len(), rev_ba.len());
    assert_eq!(state_ab.decks[0].name, state_ba.decks[0].name);
    assert_eq!(state_ab.decks[0].options, state_ba.decks[0].options);
}

#[test]
fn undo_steps_touching_synced_rows_are_dropped() {
    let (mut a, mut b, _deck_id, _note1_id, card1_id, card2_id, _card4_id) = seed_pair();
    let base_ms = 1_750_000_000_000_i64;

    // On A: step 1 answers card 1, step 2 answers card 2.
    answer_at(&mut a, card1_id, 3, base_ms + 1_000);
    answer_at(&mut a, card2_id, 3, base_ms + 2_000);
    assert_eq!(a.undoable().unwrap().unwrap().label, "Answer");

    // On B: card 2 is flagged later (touching card 2, NOT card 1).
    b.quietly(|act| {
        act.execute(
            "UPDATE cards SET flag=2, changed=?2 WHERE id=?1",
            rusqlite::params![card2_id, now_ms() + 10_000],
        )?;
        Ok(())
    })
    .unwrap();

    let stats = sync_one_way(&b, &mut a, "dev-b");
    assert_eq!(
        stats.undo_dropped, 1,
        "only card 2's undo step should be dropped"
    );
    assert_eq!(Card::read(&a, card2_id).unwrap().unwrap().flag, 2);

    // Next undo on A must undo card 1 (step 1), leaving card 2's synced state untouched!
    let undone = a.undo().unwrap().expect("card 1 undo step should survive");
    assert_eq!(undone.cards.len(), 1);
    assert_eq!(undone.cards[0].id, card1_id);
    assert_eq!(Card::read(&a, card1_id).unwrap().unwrap().reps, 0);
    assert_eq!(Card::read(&a, card2_id).unwrap().unwrap().flag, 2);
    assert!(a.undoable().unwrap().is_none());
}

#[test]
fn closed_review_packs_only_pack_new_reviews_and_respect_seen_packs() {
    let (mut a, mut b, _deck_id, _note1_id, card1_id, card2_id, _card4_id) = seed_pair();
    let base_ms = 1_750_000_000_000_i64;
    let dev_a = sync::device_id(&mut a).unwrap();

    // First day: 1 review -> 1 closed pack
    answer_at(&mut a, card1_id, 3, base_ms + 1_000);
    let packs1 = sync::build_unpacked_review_packs(&a, &dev_a, 100).unwrap();
    assert_eq!(packs1.len(), 1);
    assert_eq!(packs1[0].review_ids.len(), 1);
    sync::mark_pack_uploaded(&mut a, &packs1[0].name, &dev_a, &packs1[0].review_ids).unwrap();

    // No new reviews -> 0 packs!
    assert!(
        sync::build_unpacked_review_packs(&a, &dev_a, 100)
            .unwrap()
            .is_empty()
    );

    // Second day: 1 more review -> only that 1 review is packed (kilobytes, not full history)
    answer_at(&mut a, card2_id, 3, base_ms + DAY + 1_000);
    let packs2 = sync::build_unpacked_review_packs(&a, &dev_a, 100).unwrap();
    assert_eq!(packs2.len(), 1);
    assert_eq!(packs2[0].review_ids.len(), 1);
    assert!(packs2[0].bytes.len() < 1024);

    // Apply both cloud packs to B -> B marks them seen and does NOT queue them in sync_unpacked
    let p1 = sync::decode_reviews(&packs1[0].bytes).unwrap().0;
    let p2 = sync::decode_reviews(&packs2[0].bytes).unwrap().0;
    let stats = sync::merge_all(
        &mut b,
        &[],
        &[
            (Some(packs1[0].name.as_str()), &p1),
            (Some(packs2[0].name.as_str()), &p2),
        ],
    )
    .unwrap();
    assert_eq!(stats.reviews, 2);
    let seen = sync::seen_packs(&b).unwrap();
    assert!(seen.contains(&packs1[0].name));
    assert!(seen.contains(&packs2[0].name));
    assert!(
        sync::build_unpacked_review_packs(&b, "dev-b", 100)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn rules_per_field_merge_and_media_and_storage_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let places = Places::within(dir.path());

    // Rule 1: summary on empty folder returns exists=false and creates no review.db.
    let empty = storage::summary(&places);
    assert!(!empty.exists);
    assert!(!places.cards.exists());

    let mut store = Store::open(&places.cards).unwrap();
    let dev = sync::device_id(&mut store).unwrap();
    assert_eq!(dev.len(), 16);

    // Save custom rules on store and verify rules.times recorded.
    store
        .act("Rules", |act| {
            let mut r = Rules::read(act)?;
            r.new = 25;
            r.save(act)
        })
        .unwrap();
    let st = sync::export_state(&store, &dev).unwrap();
    assert_eq!(st.rules.as_ref().unwrap().new, 25);
    assert!(st.rules_times.contains_key("new"));

    // Media store & checksum verification.
    let png_bytes = b"\x89PNG\r\n\x1a\nfake-image-payload";
    let expected_hash = {
        use sha2::{Digest, Sha256};
        Sha256::digest(png_bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    assert!(
        sync::store_media_bytes(
            &mut store,
            &places.media,
            &expected_hash,
            "png",
            b"tampered"
        )
        .is_err()
    );
    assert!(
        sync::store_media_bytes(&mut store, &places.media, &expected_hash, "png", png_bytes)
            .unwrap()
    );
    assert_eq!(sync::list_media(&store, &places.media).unwrap().len(), 1);
    assert_eq!(
        sync::read_media_bytes(&places.media, &expected_hash)
            .unwrap()
            .as_deref(),
        Some(&png_bytes[..])
    );

    // Backdate media row so unused detection finds it immediately.
    store
        .quietly(|act| {
            act.execute("UPDATE media SET added=1 WHERE hash=?1", [&expected_hash])?;
            Ok(())
        })
        .unwrap();
    let unused = storage::find_unused_media(&store).unwrap();
    assert_eq!(unused.files, 1);
    assert_eq!(unused.bytes, png_bytes.len() as u64);

    let removed = storage::remove_unused_media(&mut store, &places.media).unwrap();
    assert_eq!(removed.files, 1);
    assert_eq!(storage::find_unused_media(&store).unwrap().files, 0);

    // Full storage summary & delete_all.
    let sum = storage::summary(&places);
    assert!(sum.exists);
    assert!(sum.cards_db_bytes > 0);
    drop(store);

    storage::delete_all(&places).unwrap();
    assert!(!storage::summary(&places).exists);
}

#[test]
fn cloud_sync_two_devices_offline_with_incremental_packs_and_optional_media() {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    let cloud: RefCell<BTreeMap<String, Vec<u8>>> = RefCell::new(BTreeMap::new());
    let run_cloud = |store: &mut Store, media_dir: &std::path::Path, sync_media: bool| {
        sync::sync_cloud_with(
            store,
            media_dir,
            "/review-v1",
            "/review-media",
            sync_media,
            |dir| {
                let prefix = format!("{dir}/");
                Ok(cloud
                    .borrow()
                    .keys()
                    .filter(|k| k.starts_with(&prefix))
                    .cloned()
                    .collect())
            },
            |path, _max| {
                cloud
                    .borrow()
                    .get(path)
                    .cloned()
                    .ok_or_else(|| format!("missing {path}"))
            },
            |path, bytes| {
                cloud.borrow_mut().insert(path.to_owned(), bytes.to_vec());
                Ok(())
            },
        )
        .unwrap()
    };

    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let places_a = Places::within(dir_a.path());
    let places_b = Places::within(dir_b.path());
    let mut a = Store::open(&places_a.cards).unwrap();
    let mut b = Store::open(&places_b.cards).unwrap();

    // Device A creates a card with an image and uploads to cloud (with media ON).
    let png = b"\x89PNG\r\n\x1a\ncloud-test-img";
    let (card_id, hash) = a
        .quietly(|act| {
            let deck = act.add_deck("Cloud", None, Some(Lang::Zh))?;
            let kind = own::Own::Word.ready(act)?;
            let stored = crate::media::put(act, &places_a.media, "img.png", png)?;
            let mut n = Note::new(
                kind.id,
                Some(Lang::Zh),
                vec![
                    "山".into(),
                    "shān".into(),
                    "mountain".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    "<img src=\"img.png\">".into(),
                    String::new(),
                ],
            );
            n.media.insert("img.png".into(), stored.hash.clone());
            act.put_note(n.clone())?;
            let c = Card::new(n.id, 0, deck.id);
            act.put_card(&c)?;
            Ok((c.id, stored.hash))
        })
        .unwrap();

    let oa1 = run_cloud(&mut a, &places_a.media, true);
    assert!(oa1.uploaded_state);
    assert_eq!(oa1.media_uploaded, 1);

    // Device B syncs with media OFF (default on Dropbox): gets card, NOT media.
    let ob1 = run_cloud(&mut b, &places_b.media, false);
    assert_eq!(ob1.merged.cards, 1);
    assert_eq!(ob1.media_downloaded, 0);
    assert!(
        sync::read_media_bytes(&places_b.media, &hash)
            .unwrap()
            .is_none()
    );

    // Now B turns media ON: downloads the missing image.
    let ob2 = run_cloud(&mut b, &places_b.media, true);
    assert_eq!(ob2.media_downloaded, 1);
    assert_eq!(
        sync::read_media_bytes(&places_b.media, &hash)
            .unwrap()
            .as_deref(),
        Some(&png[..])
    );

    // Both devices study offline on different days, then sync via cloud.
    answer_at(&mut a, card_id, 3, 1_750_000_010_000);
    answer_at(&mut b, card_id, 3, 1_750_086_420_000);

    let oa2 = run_cloud(&mut a, &places_a.media, true);
    assert_eq!(oa2.uploaded_packs, 1);
    let ob3 = run_cloud(&mut b, &places_b.media, true);
    assert_eq!(ob3.merged.reviews, 1);
    assert_eq!(ob3.uploaded_packs, 1);
    let oa3 = run_cloud(&mut a, &places_a.media, true);
    assert_eq!(oa3.merged.reviews, 1);
    assert_eq!(oa3.uploaded_packs, 0);

    // Second sync with nothing new uploads nothing (0 state, 0 packs, 0 media).
    let oa4 = run_cloud(&mut a, &places_a.media, true);
    assert!(!oa4.any());

    assert_eq!(Review::of_card(&a, card_id).unwrap().len(), 2);
    assert_eq!(Review::of_card(&b, card_id).unwrap().len(), 2);
    assert_eq!(
        Card::read(&a, card_id).unwrap().unwrap().memory,
        Card::read(&b, card_id).unwrap().unwrap().memory
    );
}

#[test]
fn merge_from_db_copies_media_rows() {
    let mut a = Store::in_memory().unwrap();
    let mut b = Store::in_memory().unwrap();
    let hash = "a".repeat(64);
    b.quietly(|act| {
        act.execute(
            "INSERT INTO media(hash, ending, size, added) VALUES(?1, 'png', 123, 1000)",
            [&hash],
        )?;
        Ok(())
    })
    .unwrap();
    sync::merge_from_db(&mut a, &b).unwrap();
    let found: Option<(String, i64)> = a
        .query_row(
            "SELECT ending, size FROM media WHERE hash = ?1",
            [&hash],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();
    assert_eq!(found, Some(("png".into(), 123)));
}

#[test]
fn undo_sole_review_syncs_back_to_new() {
    use crate::store::Phase;
    let (mut a, mut b, _, _, card_id, _, _) = seed_pair();

    // Device A answers the card once, then syncs to B.
    let now = 1_750_000_010_000;
    answer_at(&mut a, card_id, 3, now);
    sync_one_way(&a, &mut b, "dev-a");
    sync_one_way(&b, &mut a, "dev-b");
    assert_eq!(Card::read(&b, card_id).unwrap().unwrap().reps, 1);

    // Device A undoes that sole review via Store::undo (deleting the review row and recording a tombstone).
    a.undo().unwrap();
    assert_eq!(Review::of_card(&a, card_id).unwrap().len(), 0);

    sync_one_way(&a, &mut b, "dev-a");
    sync_one_way(&b, &mut a, "dev-b");
    let cb = Card::read(&b, card_id).unwrap().unwrap();
    assert_eq!(Review::of_card(&b, card_id).unwrap().len(), 0);
    assert_eq!(cb.phase, Phase::Review);
    assert!(cb.due_day.is_none());
    assert!(cb.due_at.is_none());
    assert_eq!(cb.reps, 0);
    assert!(cb.memory.is_none());
}

#[test]
fn note_guid_collision_remaps_incoming_cards_and_reviews() {
    let mut a = Store::in_memory().unwrap();
    let mut b = Store::in_memory().unwrap();
    let shared_guid = "shared-note-guid-001";

    let (_, note_a) = a
        .quietly(|act| {
            let d = act.add_deck("Deck", None, Some(Lang::Zh))?;
            let k = own::Own::Word.ready(act)?;
            let mut n = Note::new(
                k.id,
                Some(Lang::Zh),
                vec![
                    "山".into(),
                    "shān".into(),
                    "mountain".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            );
            n.guid = shared_guid.into();
            n.changed = 1_700_000_000_000;
            act.put_note(n.clone())?;
            act.put_card(&Card::new(n.id, 0, d.id))?;
            Ok((d, n))
        })
        .unwrap();

    let card_b_ord1 = b
        .quietly(|act| {
            let d = act.add_deck("Deck", None, Some(Lang::Zh))?;
            let k = own::Own::Word.ready(act)?;
            let mut n = Note::new(
                k.id,
                Some(Lang::Zh),
                vec![
                    "山".into(),
                    "shān".into(),
                    "mountain".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            );
            n.guid = shared_guid.into();
            n.changed = 1_700_000_010_000;
            act.put_note(n.clone())?;
            let c1 = Card::new(n.id, 1, d.id);
            act.put_card(&c1)?;
            Ok(c1.id)
        })
        .unwrap();

    answer_at(&mut b, card_b_ord1, 3, 1_750_000_020_000);
    sync_one_way(&b, &mut a, "dev-b");

    // Note A survived, and incoming ord=1 card from B reattached to note A with its review.
    let cards_on_a: Vec<Card> = a
        .prepare("SELECT id FROM cards WHERE note = ?1 ORDER BY ord")
        .unwrap()
        .query_map([note_a.id], |r| r.get::<_, i64>(0))
        .unwrap()
        .map(|id| Card::read(&a, id.unwrap()).unwrap().unwrap())
        .collect();
    assert_eq!(cards_on_a.len(), 2);
    assert_eq!(cards_on_a[1].ord, 1);
    assert_eq!(Review::of_card(&a, cards_on_a[1].id).unwrap().len(), 1);
}

#[test]
fn plus_decks_merges_per_language_offline() {
    let mut a = Store::in_memory().unwrap();
    let mut b = Store::in_memory().unwrap();
    let (dzh, dja) = a
        .quietly(|act| {
            let d1 = act.add_deck("Zh", None, Some(Lang::Zh))?;
            let d2 = act.add_deck("Ja", None, Some(Lang::Ja))?;
            Ok((d1.id, d2.id))
        })
        .unwrap();
    sync_one_way(&a, &mut b, "dev-a");

    a.act("Plus Zh", |act| {
        let mut r = Rules::read(act)?;
        r.set_plus_deck(Lang::Zh, Some(dzh));
        r.save(act)
    })
    .unwrap();
    b.act("Plus Ja", |act| {
        let mut r = Rules::read(act)?;
        r.set_plus_deck(Lang::Ja, Some(dja));
        r.save(act)
    })
    .unwrap();

    sync_one_way(&a, &mut b, "dev-a");
    sync_one_way(&b, &mut a, "dev-b");
    let ra = Rules::read(&a).unwrap();
    let rb = Rules::read(&b).unwrap();
    assert_eq!(ra.plus_deck(Lang::Zh), Some(dzh));
    assert_eq!(ra.plus_deck(Lang::Ja), Some(dja));
    assert_eq!(rb.plus_deck(Lang::Zh), Some(dzh));
    assert_eq!(rb.plus_deck(Lang::Ja), Some(dja));
}

#[test]
fn learn_ahead_rule_syncs_enable_change_and_disable() {
    let mut a = Store::in_memory().unwrap();
    let mut b = Store::in_memory().unwrap();
    assert_eq!(Rules::read(&a).unwrap().learn_ahead, None);
    assert_eq!(Rules::read(&b).unwrap().learn_ahead, None);

    // Enable on A -> syncs to B.
    a.act("Enable learn ahead", |act| {
        let mut r = Rules::read(act)?;
        r.learn_ahead = Some(20);
        r.save(act)
    })
    .unwrap();
    sync_one_way(&a, &mut b, "dev-a");
    assert_eq!(Rules::read(&b).unwrap().learn_ahead, Some(20));

    // Adjust on B -> syncs back to A.
    b.act("Change learn ahead", |act| {
        let mut r = Rules::read(act)?;
        r.learn_ahead = Some(35);
        r.save(act)
    })
    .unwrap();
    sync_one_way(&b, &mut a, "dev-b");
    assert_eq!(Rules::read(&a).unwrap().learn_ahead, Some(35));

    // Disable on A -> syncs to B.
    a.act("Disable learn ahead", |act| {
        let mut r = Rules::read(act)?;
        r.learn_ahead = None;
        r.save(act)
    })
    .unwrap();
    sync_one_way(&a, &mut b, "dev-a");
    assert_eq!(Rules::read(&b).unwrap().learn_ahead, None);
}

/// Both ends of a connection in memory.
struct Pipe {
    from: std::sync::mpsc::Receiver<Vec<u8>>,
    to: std::sync::mpsc::Sender<Vec<u8>>,
    rest: std::collections::VecDeque<u8>,
}

fn pipe() -> (Pipe, Pipe) {
    let (to_b, from_a) = std::sync::mpsc::channel();
    let (to_a, from_b) = std::sync::mpsc::channel();
    let end = |from, to| Pipe {
        from,
        to,
        rest: Default::default(),
    };
    (end(from_b, to_b), end(from_a, to_a))
}

impl std::io::Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.rest.is_empty() {
            let next = self.from.recv();
            self.rest
                .extend(next.map_err(|_| std::io::ErrorKind::UnexpectedEof)?);
        }
        self.rest.read(buf)
    }
}

impl std::io::Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let sent = self.to.send(buf.to_vec());
        sent.map_err(|_| std::io::ErrorKind::BrokenPipe)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// As a phone without the shared code talks: message by message.
struct OldPhone(Pipe);

impl OldPhone {
    fn read(&mut self) -> serde_json::Value {
        loop {
            let message: serde_json::Value = serde_json::from_slice(&self.bytes()).unwrap();
            if message.get("busy").is_none() {
                return message;
            }
        }
    }

    fn bytes(&mut self) -> Vec<u8> {
        use std::io::Read;
        let mut size = [0; 4];
        self.0.read_exact(&mut size).unwrap();
        let mut bytes = vec![0; u32::from_be_bytes(size) as usize];
        self.0.read_exact(&mut bytes).unwrap();
        bytes
    }

    fn blob(&mut self) -> Vec<u8> {
        let mut all = Vec::new();
        loop {
            let part = self.bytes();
            if part.is_empty() {
                return all;
            }
            all.extend(part);
        }
    }

    fn write(&mut self, bytes: &[u8]) {
        use std::io::Write;
        self.0
            .write_all(&(bytes.len() as u32).to_be_bytes())
            .unwrap();
        self.0.write_all(bytes).unwrap();
    }

    fn say(&mut self, message: serde_json::Value) {
        self.write(message.to_string().as_bytes());
    }

    fn send(&mut self, message: serde_json::Value, blob: &[u8]) {
        self.say(message);
        if !blob.is_empty() {
            self.write(blob);
        }
        self.write(&[]);
    }
}

#[test]
fn every_whole_number_of_the_lan_messages_fits_androids_json() {
    let (mut a, _, _, _, card, ..) = seed_pair();
    for month in 0..40 {
        answer_at(&mut a, card, 3, 1_600_000_000_000 + month * 31 * DAY);
    }
    let buckets = sync::review_buckets(&a).unwrap();
    assert!(buckets.len() > 30);
    // Above that, org.json reads a number as a fraction.
    assert!(buckets.iter().all(|b| i64::try_from(b.xor_hash).is_ok()));
    // Versions up to 2026.12.28.00 send one bit more.
    let mut old = buckets.clone();
    old.iter_mut().for_each(|b| b.xor_hash |= 1 << 63);
    assert!(sync::diff_buckets(&buckets, &old).is_empty());
    assert!(sync::diff_buckets(&old, &buckets).is_empty());
    old[3].xor_hash ^= 4;
    assert_eq!(sync::diff_buckets(&buckets, &old), [buckets[3].bucket]);
}

#[test]
fn damaged_review_data_does_not_stop_a_lan_sync() {
    use serde_json::json;
    let (mut a, mut b, _, _, card, card2, _) = seed_pair();
    answer_at(&mut a, card, 3, 1_750_000_010_000);
    answer_at(&mut b, card2, 3, 1_750_086_420_000);
    let days = sync::diff_buckets(&sync::review_buckets(&b).unwrap(), &[]);
    let good = sync::export_reviews_in_buckets(&b, "dev-b", &days, 100).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (mut desktop, phone) = pipe();
    let mut phone = OldPhone(phone);
    std::thread::scope(|threads| {
        threads.spawn(|| {
            assert_eq!(phone.read()["kind"], "review_hello");
            assert!(!phone.blob().is_empty());
            // A number that went through org.json, and a state cut in half.
            phone.send(
                json!({"kind": "review_hello", "device": "b",
                    "buckets": [{"bucket": 675, "count": 1, "xor_hash": 1.757595773650582e19, "sum_id": 1}],
                    "media": [{"hash": 5}]}),
                b"half a state",
            );
            assert_eq!(phone.read()["kind"], "review_pack");
            let (pack, _) = sync::decode_reviews(&phone.blob()).unwrap();
            assert_eq!(pack.reviews.len(), 1);
            assert_eq!(phone.read()["kind"], "review_packs_done");
            phone.send(json!({"kind": "review_pack"}), b"damaged");
            phone.send(
                json!({"kind": "review_pack"}),
                &sync::encode_reviews(&good[0]).unwrap(),
            );
            phone.say(json!({"kind": "review_packs_done"}));
            assert_eq!(phone.read()["kind"], "review_media_want");
            phone.say(json!({"kind": "review_media_want", "hashes": ["x", 5]}));
            assert_eq!(phone.read()["kind"], "review_media_done");
            phone.send(
                json!({"kind": "review_media_file", "hash": "ff", "ending": "png"}),
                b"x",
            );
            phone.say(json!({"kind": "review_media_done"}));
            // The books come next on the same connection.
            assert_eq!(phone.read()["next"], true);
        });
        let out = sync::exchange_lan(&mut a, dir.path(), 3, true, &mut desktop).unwrap();
        OldPhone(desktop).say(json!({"next": true}));
        assert_eq!(out.merged.reviews, 1);
        assert_eq!(out.problems.len(), 3, "{:?}", out.problems);
    });
    assert_eq!(Review::of_card(&a, card2).unwrap().len(), 1);
}

#[test]
fn one_damaged_entry_is_left_out_of_a_state() {
    let (a, ..) = seed_pair();
    let mut state = serde_json::to_value(sync::export_state(&a, "dev-a").unwrap()).unwrap();
    state["notes"][1]["fields"] = serde_json::json!(5);
    state["kinds"][0]["new in a later version"] = serde_json::json!([1]);
    let raw = zstd::stream::encode_all(state.to_string().as_bytes(), 3).unwrap();
    let mut b = Store::in_memory().unwrap();
    let mut problems = Vec::new();
    let received = sync::Received {
        states: vec![raw, b"nothing".to_vec()],
        reviews: Vec::new(),
    };
    let merged = sync::merge_received(&mut b, &received, &mut problems);
    assert_eq!((merged.notes, merged.cards), (2, 2));
    assert_eq!(problems.len(), 2, "{problems:?}");
}

#[test]
fn one_damaged_file_in_dropbox_does_not_block_the_others() {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    let (mut a, mut b, _, _, card, card2, _) = seed_pair();
    answer_at(&mut a, card, 3, 1_750_000_010_000);
    answer_at(&mut b, card2, 3, 1_750_086_420_000);
    let cloud: RefCell<BTreeMap<String, Vec<u8>>> = RefCell::default();
    let dir = tempfile::tempdir().unwrap();
    let run = |store: &mut Store| {
        sync::sync_cloud_with(
            store,
            dir.path(),
            "/r",
            "/m",
            false,
            |_| Ok(cloud.borrow().keys().cloned().collect()),
            |path, _| match path {
                "/r/rev-gone.zst" => Err("not there".into()),
                _ => Ok(cloud.borrow()[path].clone()),
            },
            |path, bytes| {
                cloud.borrow_mut().insert(path.into(), bytes.into());
                Ok(())
            },
        )
        .unwrap()
    };
    run(&mut b);
    for bad in ["state-0123456789abcdef.zst", "rev-bad.zst", "rev-gone.zst"] {
        cloud
            .borrow_mut()
            .insert(format!("/r/{bad}"), b"damaged".to_vec());
    }
    let first = run(&mut a);
    assert_eq!((first.merged.reviews, first.uploaded_packs), (1, 1));
    assert_eq!(first.problems.len(), 3, "{:?}", first.problems);
    // They may be whole next time: they are not marked as seen.
    assert_eq!(run(&mut a).problems.len(), 3);
}

#[test]
fn cards_that_cannot_be_opened_do_not_stop_the_other_device() {
    let (a, ..) = seed_pair();
    let cards = sync::export_state(&a, "a").unwrap().cards.len();
    let good = tempfile::tempdir().unwrap();
    let bad = tempfile::tempdir().unwrap();
    let places = |dir: &tempfile::TempDir| crate::desk::Places::within(dir.path());
    {
        let mut store = Store::open(&places(&good).cards).unwrap();
        sync::merge_from_db(&mut store, &a).unwrap();
    }
    std::fs::create_dir(places(&bad).cards).unwrap();
    for broken_desktop in [true, false] {
        let (mut desktop, mut phone) = pipe();
        let (here, there) = if broken_desktop {
            (&bad, &good)
        } else {
            (&good, &bad)
        };
        let (here, there) = (places(here), places(there));
        let (d, p) = std::thread::scope(|s| {
            let p = s.spawn(|| sync::exchange_lan_at(&there, 3, false, &mut phone).unwrap());
            let d = sync::exchange_lan_at(&here, 3, true, &mut desktop).unwrap();
            (d, p.join().unwrap())
        });
        let (broken, fine) = if broken_desktop { (d, p) } else { (p, d) };
        assert_eq!(broken.problems.len(), 1, "{:?}", broken.problems);
        assert!(broken.total_items() == 0 && fine.problems.is_empty());
        let store = Store::open(&places(&good).cards).unwrap();
        assert_eq!(sync::export_state(&store, "a").unwrap().cards.len(), cards);
    }
}

#[test]
fn deleted_deck_is_restored_when_a_card_in_it_changed_later_in_both_directions() {
    let (mut a, mut b, deck_id, _, card1_id, card2_id, _) = seed_pair();
    let deck_changed = Deck::read(&a, deck_id).unwrap().unwrap().changed;
    // Device A deletes the deck (and its cards) after the deck was created.
    a.quietly(|act| act.delete_deck(deck_id, None)).unwrap();
    // Stamp A's deletion tombstones at t_del > deck.changed, and B's later card edit at t_edit > t_del.
    let t_del = deck_changed + 10_000;
    let t_edit = t_del + 10_000;
    a.quietly(|act| {
        act.execute("UPDATE gone SET at=?1", [t_del])?;
        Ok(())
    })
    .unwrap();
    // Device B modifies card1 (flag + newer changed timestamp) while card2 stays unchanged.
    b.quietly(|act| {
        act.execute(
            "UPDATE cards SET flag=2, changed=?1 WHERE id=?2",
            rusqlite::params![t_edit, card1_id],
        )?;
        Ok(())
    })
    .unwrap();

    // Merge in both directions: A<-B and B<-A.
    let state_a = sync::export_state(&a, "dev-a").unwrap();
    let state_b = sync::export_state(&b, "dev-b").unwrap();
    sync::merge_all(&mut a, &[state_b], &[]).unwrap();
    sync::merge_all(&mut b, &[state_a], &[]).unwrap();

    let (snap_a, rev_a) = canonical_snapshot(&a);
    let (snap_b, rev_b) = canonical_snapshot(&b);
    assert_eq!(snap_a, snap_b, "both devices must converge identically");
    assert_eq!(rev_a, rev_b);

    // Deck is kept/brought back for the surviving card1, while unchanged card2 stayed deleted.
    assert!(snap_a.decks.iter().any(|d| d.id == deck_id));
    assert_eq!(snap_a.cards.len(), 1);
    assert_eq!(snap_a.cards[0].id, card1_id);
    assert_eq!(snap_a.cards[0].deck, deck_id);
    assert_eq!(snap_a.cards[0].flag, 2);
    assert!(!snap_a.cards.iter().any(|c| c.id == card2_id));
}
