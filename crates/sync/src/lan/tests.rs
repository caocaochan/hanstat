use super::*;

// Simultaneous offline edits must converge in a single exchange. Repeat
// with an old peer, then forward through a third device and replay.
#[test]
fn sync_same_clock_edits_converge_and_survive_replay() {
    use serde_json::json;
    let book = id('d');
    macro_rules! converge {
        ($ty:ty, $one:expr, $two:expr) => {{
            let one: $ty = serde_json::from_value($one).unwrap();
            let two: $ty = serde_json::from_value($two).unwrap();
            let (mut a, mut b) = (one.clone(), two.clone());
            a.merge(&two);
            b.merge(&one);
            assert_eq!(a, b, "{}", stringify!($ty));
            let mut third = <$ty>::default();
            third.merge(&serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap());
            assert_eq!(third, a);
            for old in [&one, &two, &a] {
                assert!(!third.merge(old), "replay of {}", stringify!($ty));
                assert_eq!(third, a);
            }
            a
        }};
    }
    let history = |minutes, chars, day, finished| {
        json!({
            "goals": [{"from_day":20, "minutes":minutes,"chars":chars,"updated_at":1}],
            "book_started":{(book.clone()):{"at":8,"day":day}},
            "book_finished":{(book.clone()):{"at":9,"finished_secs":finished}}
        })
    };
    let result = converge!(
        GoalHistorySync,
        history(30, 0, Some(12), Some(5)),
        history(10, 300, None, None)
    );
    assert_eq!(result.book_finished[&book].finished_secs, None);
    assert_eq!(result.book_started[&book].day, None);
    let flag = |value| json!({"value":value,"at":5});
    let hidden = |v| json!({"books":{(book.clone()):flag(v)}});
    assert!(!converge!(HiddenRecentSync, hidden(true), hidden(false)).books[&book].value);
    let plan = |v, mode| {
        json!({"mode":mode,"settings_updated_at":50,
            "excluded":{(book.clone()):flag(v)},
            "excluded_by_lang":{"zh":{(book.clone()):flag(v)}},
            "manual_order":{(book.clone()):{"at":7,"rank":if v {Some(2)} else {None}}}
        })
    };
    converge!(ReadingPlanSync, plan(true, "a"), plan(false, "b"));
    let overrides = |v| json!({"entries":{"zh":{"字":flag(v)}}});
    converge!(UserDictOverridesSync, overrides(true), overrides(false));
    let analysis = |enc| json!({"books":{(book.clone()):{"encoding":enc,"updated_at":1}}});
    converge!(AnalysisOverridesSync, analysis("gbk"), analysis("utf8"));
    let rating =
        |score| json!({"books":{(book.clone()):{"score_hundredths":score,"updated_at":7000}}});
    converge!(BookStyleRatingsSync, rating(10), rating(20));
    let theme = |name| json!({"themes":[{"id":"mine","name":name,"updated_at":7}]});
    converge!(CustomThemesSync, theme("one"), theme("two"));
    let binding = |name| json!({"book_presets":{(book.clone()):{"at":30,"preset_id":name}}});
    converge!(ReaderPresetsSync, binding(Some("one")), binding(None));
    let saved = |fields| json!({"items":[{"word":"字","fields_json":fields,"updated_at":7}]});
    converge!(SavedWordsSync, saved("abc"), saved("xyz"));
    let link = json!({"links":{(book.clone()):{"updated_at":10,"journey_id":"j"}}});
    let removed = json!({"removed":{(book.clone()):10}});
    assert!(converge!(LastingTalesSync, link, removed).links.is_empty());
    let rekey = |target| json!({"rekeyed_books":{(book.clone()):{"new_id":target,"at":42}}});
    converge!(SyncTombstones, rekey(id('a')), rekey(id('b')));
}

#[test]
fn sync_catalogue_audio_and_options_do_not_depend_on_merge_order() {
    let make = |audio, options: &str| CatalogueRegistrySync {
        entries: BTreeMap::from([(
            "site:01".into(),
            CatalogueEntrySync {
                book_id: id('a'),
                chapter_count: 8,
                has_audio: audio,
                options_json: options.into(),
                updated_at: 50,
            },
        )]),
        ..Default::default()
    };
    let (a, b) = (make(true, "a"), make(false, "b"));
    let mut left = a.clone();
    let mut right = b.clone();
    left.merge_with_rekeys(&b);
    right.merge_with_rekeys(&a);
    assert_eq!(left, right);
    assert!(left.entries["site:01"].has_audio);
    assert!(!left.merge_with_rekeys(&a).0);
    assert!(!right.merge_with_rekeys(&b).0);
}

#[test]
fn sync_cell_clears_and_note_edits_win_replays_in_both_directions() {
    assert_eq!(
        lww_custom_cell(Some("x"), 9, None, 9),
        CustomCellAction::Clear
    );
    assert_eq!(
        lww_custom_cell(None, 9, Some("x"), 9),
        CustomCellAction::Keep
    );
    assert_eq!(
        lww_custom_cell(Some("a"), 9, Some("z"), 9),
        CustomCellAction::Set
    );
    assert_eq!(
        lww_custom_cell(Some("z"), 9, Some("a"), 9),
        CustomCellAction::Keep
    );
    let item = |note: &str| SavedItem {
        id: "id".into(),
        spine: 1,
        start: 1,
        end: 3,
        passage: Some("text".into()),
        note: note.into(),
        updated_at: 42,
    };
    let (mut a, mut b) = (vec![item("note")], vec![item("")]);
    assert!(merge_saved_items(&mut a, &b, None));
    assert!(!merge_saved_items(&mut b, &[item("note")], None));
    assert_eq!(a, b);
}

#[test]
fn sync_popup_word_colours_and_explicit_resets_survive_reexport() {
    let old: PopupSyncSettings = serde_json::from_str(r#"{"tone_colors":true}"#).unwrap();
    assert_eq!(old.tone_colors_word, None);
    assert_eq!(old.tone_rgb, None);
    let value = PopupSyncSettings {
        tone_rgb: Some(vec![]),
        tone_colors_word: Some(true),
        pitch_colors_word: Some(false),
        gender_colors_word: Some(true),
        ..Default::default()
    };
    let wire = serde_json::to_value(&value).unwrap();
    assert_eq!(wire["freq_sort_dict"], "");
    assert_eq!(wire["collapsed_dicts"], serde_json::json!([]));
    assert_eq!(wire["tone_rgb"], serde_json::json!([]));
    assert_eq!(wire["pitch_colors_word"], false);
    assert_eq!(
        serde_json::from_value::<PopupSyncSettings>(wire).unwrap(),
        value
    );
}

#[test]
fn sync_preferences_gate_every_portable_setting_in_both_directions() {
    let empty = SettingsChoice::default();
    let obj = serde_json::to_value(empty).unwrap();
    let names = obj.as_object().unwrap();
    let prefs = serde_json::to_value(PeerSyncPrefs::default()).unwrap();
    let mut off = prefs.clone();
    for v in off.as_object_mut().unwrap().values_mut() {
        *v = if v.is_boolean() {
            false.into()
        } else {
            0.into()
        };
    }
    let off: PeerSyncPrefs = serde_json::from_value(off).unwrap();
    assert_eq!(off.settings_choice(), empty);
    for name in names.keys() {
        let key = if name == "dict_manifest" {
            "dict_bundles"
        } else {
            name.as_str()
        };
        let on = crate::sync_choices::set_part(off, key, true);
        let mut expected = obj.clone();
        expected[name] = true.into();
        let choice: SettingsChoice = serde_json::from_value(expected).unwrap();
        assert_eq!(on.settings_choice(), choice, "{key}");
        assert_eq!(choice.count(), 1, "{key}");
        assert!(
            choice.any() && choice.within(choice) && !choice.within(empty),
            "{key}"
        );
        assert_eq!(on.and(off).settings_choice(), empty);
        assert_eq!(off.and(on).settings_choice(), empty);
        assert_eq!(choice.and(choice), choice);
        assert_eq!(choice.and(empty), empty);
        assert_eq!(empty.and(choice), empty);
    }
    let mut clocks = SettingsSyncTimestamps::default();
    clocks.adopt("reader_prefs", 100);
    clocks.touch_at("reader_prefs", 50);
    assert_eq!(clocks.get("reader_prefs"), 101);
    let mut offer = PortableSettings {
        reader_prefs: Some(ReaderLearningSync {
            updated_at: 102,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(offer.edit_time("reader_prefs"), 102);
    offer.updated_at.insert("reader_prefs".into(), 103);
    assert_eq!(offer.edit_time("reader_prefs"), 103);
}

fn id(byte: char) -> String {
    std::iter::repeat_n(byte, 64).collect()
}

#[test]
fn dictionary_titles_match_across_revisions() {
    assert_eq!(dict_title_key("CC-CEDICT [2026-11-16]"), "CC-CEDICT");
    assert_eq!(dict_title_key(" 汉语大词典 "), "汉语大词典");
    assert_eq!(dict_title_key("[only]"), "[only]");
    let cfg = DictionaryConfig {
        ordered_titles: vec![
            "Moe [v1]".into(),
            "CC-CEDICT [2026-11-16]".into(),
            "Moe [v2]".into(),
            "汉语大词典".into(),
        ],
        enabled_titles: vec!["CC-CEDICT [2026-11-16]".into(), "Moe [v2]".into()],
    };
    // The phone updated CC-CEDICT: its new title still ranks second.
    assert_eq!(cfg.rank_of("CC-CEDICT [2026-12-10]"), Some(1));
    assert_eq!(cfg.enabled_of("CC-CEDICT [2026-12-10]"), Some(true));
    // An exact title wins over another revision of the same name.
    assert_eq!(cfg.rank_of("Moe [v2]"), Some(2));
    assert_eq!(cfg.enabled_of("Moe [v1]"), Some(false));
    assert_eq!(cfg.rank_of("Moe [v3]"), Some(0));
    assert_eq!(cfg.rank_of("Unknown"), None);
    assert_eq!(cfg.enabled_of("Unknown"), None);
}

#[test]
fn settings_validation_and_selection() {
    let valid = PortableSettings {
        direction: Some(DirectionSettings {
            vertical: true,
            spread: false,
            continuous_scroll: false,
        }),
        typography: Some(TypographySettings {
            sans_default: true,
            font_size: 22,
            line_spacing_hundredths: 180,
            paragraph_spacing_hundredths: Some(84),
            margins_hundredths: 100,
        }),
        theme: Some(ThemeSettings {
            id: "paper-dark".into(),
            dark: true,
            paper: "#2c1f1b".into(),
            ink: "#ede6d3".into(),
        }),
        dictionaries: Some(DictionaryConfig {
            ordered_titles: vec!["CC-CEDICT".into(), "汉语大词典".into()],
            enabled_titles: vec!["CC-CEDICT".into()],
        }),
        vocabulary: None,
        ..Default::default()
    };
    assert!(validate_settings(&valid).is_ok());
    assert!(
        select_settings(
            &valid,
            SettingsChoice {
                direction: true,
                typography: true,
                theme: false,
                dict_order: true,
                dict_enabled: false,
                vocabulary: false,
                ..Default::default()
            }
        )
        .is_ok()
    );

    let partial = PortableSettings {
        direction: valid.direction,
        ..Default::default()
    };
    assert!(
        select_settings(
            &partial,
            SettingsChoice {
                direction: true,
                typography: true,
                theme: false,
                dict_order: false,
                dict_enabled: false,
                vocabulary: false,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        select_settings(
            &partial,
            SettingsChoice {
                dict_order: true,
                ..SettingsChoice::default()
            }
        )
        .is_err()
    );

    let bad_color = PortableSettings {
        theme: Some(ThemeSettings {
            id: "paper".into(),
            dark: false,
            paper: "not-hex".into(),
            ink: "#1b1b1b".into(),
        }),
        ..PortableSettings::default()
    };
    assert!(validate_settings(&bad_color).is_err());

    let bad_font = PortableSettings {
        typography: Some(TypographySettings {
            sans_default: false,
            font_size: 99,
            line_spacing_hundredths: 180,
            paragraph_spacing_hundredths: None,
            margins_hundredths: 100,
        }),
        ..PortableSettings::default()
    };
    assert!(validate_settings(&bad_font).is_err());
}

/// Versions up to 2026.12.28.00 refuse a sync with a `font_size` outside 12–48.
#[test]
fn large_and_small_text_sizes_are_sent_beside_one_old_versions_take() {
    for (size, old) in [(8, 12), (12, 12), (22, 22), (48, 48), (60, 48), (96, 48)] {
        let mut sent = PortableSettings {
            typography: Some(TypographySettings {
                sans_default: false,
                font_size: size,
                line_spacing_hundredths: 170,
                paragraph_spacing_hundredths: None,
                margins_hundredths: 100,
            }),
            ..PortableSettings::default()
        };
        sent.layout_by_form.insert(
            "ereader".into(),
            FormFactorLayoutSettings {
                font_size: size,
                margins_hundredths: 100,
                ..Default::default()
            },
        );
        sanitize_settings(&mut sent);
        validate_settings(&sent).unwrap();
        let wire = serde_json::to_value(&sent).unwrap();
        for part in [&wire["typography"], &wire["layout_by_form"]["ereader"]] {
            assert_eq!(part["font_size"], old);
            assert_eq!(part.get("text_size").is_some(), size != old);
        }
        let got: PortableSettings = serde_json::from_value(wire).unwrap();
        assert_eq!(got.typography.unwrap().font_size, size);
        assert_eq!(got.layout_by_form["ereader"].font_size, size);
    }
}

#[test]
fn what_two_devices_say_of_a_book_is_joined() {
    use hanstat_reading_core::cover::CoverMark;
    let one = ShelfMeta {
        title: Some("Mine".into()),
        title_at: 9,
        cover: Some(CoverMark::title_card(4)),
        read: Some(true),
        ..Default::default()
    };
    // Synced last, but it never heard of the new name.
    let two = ShelfMeta {
        title: Some("File".into()),
        author: Some(String::new()),
        author_at: 3,
        series_cleared: true,
        series_at: 2,
        cover: Some(CoverMark::original(5)),
        read: Some(false),
        ..Default::default()
    };
    for (mut a, b) in [(one.clone(), two.clone()), (two, one)] {
        a.take_newer(&b);
        assert_eq!((a.title.as_deref(), a.title_at), (Some("Mine"), 9));
        assert_eq!((a.author.as_deref(), a.author_at), (Some(""), 3));
        assert!(a.series_cleared && a.series_at == 2 && a.read == Some(true));
        assert!(a.cover.unwrap().is_original());
    }
}

#[test]
fn shelf_only_offer_validates_and_selects() {
    let offer = Offer {
        id: id('a'),
        title: "雾渡".into(),
        filename: "wudu.epub".into(),
        format: BookFormat::Epub,
        bytes: None,
        place: None,
        options: None,
        shelf: Some(ShelfMeta {
            title: Some("雾渡".into()),
            series: Some("江南夜行".into()),
            series_index_tenths: Some(25),
            read: Some(true),
            script: None,
            ..Default::default()
        }),
        saved_items: None,
        audio_files: Vec::new(),
        analysis: None,
        added_at: 0,
    };
    assert!(validate_offers(std::slice::from_ref(&offer)).is_ok());
    let pick = Choice {
        id: offer.id.clone(),
        shelf: true,
        ..Choice::default()
    };
    assert_eq!(
        select(std::slice::from_ref(&offer), &[pick]).unwrap().len(),
        1
    );

    let unoffered_file = Choice {
        id: offer.id.clone(),
        file: true,
        ..Choice::default()
    };
    assert!(select(std::slice::from_ref(&offer), &[unoffered_file]).is_err());
}

#[test]
fn compare_places_handles_backward_and_conflicts() {
    let base_rev = id('1');
    let next_rev = id('2');
    let other_rev = id('3');
    let local = Place {
        locator: BookPosition {
            spine: 3,
            source: 500,
        },
        revision: base_rev.clone(),
        base: Some(base_rev.clone()),
        passage: None,
        history: Vec::new(),
        updated_at: 0,
        finished: false,
        progress_bps: None,
    };
    // Peer intentionally moved backward from our synced revision: must apply, not conflict.
    let backward = Place {
        locator: BookPosition {
            spine: 1,
            source: 40,
        },
        revision: next_rev.clone(),
        base: Some(base_rev.clone()),
        passage: None,
        history: vec![base_rev.clone()],
        updated_at: 0,
        finished: false,
        progress_bps: None,
    };
    assert_eq!(compare_places(Some(&local), &backward), PlaceChange::Apply);

    // Multi-step offline advance (base_rev -> next_rev -> rev3) still fast-forwards via history.
    let rev3 = id('4');
    let multi_step = Place {
        locator: BookPosition {
            spine: 6,
            source: 20,
        },
        revision: rev3,
        base: Some(next_rev.clone()),
        passage: None,
        history: vec![base_rev.clone(), next_rev],
        updated_at: 0,
        finished: false,
        progress_bps: None,
    };
    assert_eq!(
        compare_places(Some(&local), &multi_step),
        PlaceChange::Apply
    );
    assert_eq!(
        compare_places(Some(&multi_step), &local),
        PlaceChange::Older
    );

    // Nobody knows which of two places without a time is the later one.
    let divergent = Place {
        locator: BookPosition {
            spine: 4,
            source: 10,
        },
        revision: other_rev,
        base: None,
        passage: None,
        history: Vec::new(),
        updated_at: 0,
        finished: false,
        progress_bps: None,
    };
    assert_eq!(
        compare_places(Some(&local), &divergent),
        PlaceChange::Conflict
    );
}

#[test]
fn the_later_of_two_places_read_apart_wins_on_both_devices() {
    let place = |rev: char, spine: u32, source: u32, updated_at: u64| Place {
        locator: BookPosition { spine, source },
        revision: id(rev),
        base: None,
        passage: None,
        history: Vec::new(),
        updated_at,
        finished: false,
        progress_bps: None,
    };
    let (phone, desk) = (place('1', 3, 500, 1_000), place('2', 9, 20, 2_000));
    assert_eq!(compare_places(Some(&phone), &desk), PlaceChange::Apply);
    assert_eq!(compare_places(Some(&desk), &phone), PlaceChange::Older);
    // Opened for a look only, and later: that isn't where the reader is.
    let looked = place('3', 0, 0, 9_000);
    assert_eq!(compare_places(Some(&phone), &looked), PlaceChange::Older);
    assert_eq!(compare_places(Some(&looked), &phone), PlaceChange::Apply);
    // Back to the start from the shared place is meant, and the time doesn't
    // count: one device read on from what the other has.
    let mut back = place('4', 0, 0, 500);
    back.history.push(phone.revision.clone());
    assert_eq!(compare_places(Some(&phone), &back), PlaceChange::Apply);
    let same_time = place('5', 4, 1, 1_000);
    assert_eq!(
        compare_places(Some(&phone), &same_time),
        PlaceChange::Conflict
    );

    // The phone goes to the computer's place and can go back to its own.
    let book = id('b');
    let left = |from: &Place, to: &Place, at: u64| {
        LeftPlace::of(Some(from), to, (&book, "雾渡"), "Desk", at)
    };
    assert!(left(&phone, &back, 1).is_none(), "nothing was left behind");
    assert!(left(&looked, &desk, 1).is_none());
    assert!(
        left(&phone, &place('6', 3, 600, 3_000), 1).is_none(),
        "near"
    );
    let mut places = LeftPlaces::default();
    places.add(left(&phone, &desk, 5).unwrap());
    places.add(left(&phone, &place('7', 11, 0, 4_000), 6).unwrap());
    assert_eq!((places.0.len(), places.0[0].chapter), (1, 12));
    places.prune(40 * 86_400_000);
    assert!(places.0.is_empty());
}

#[test]
fn long_notes_arrive_whole_and_older_versions_get_their_start() {
    let note = "注".repeat(3_000);
    let whole = SavedItem {
        id: "n1".into(),
        spine: 0,
        start: 1,
        end: 9,
        passage: Some(format!("{note}文")),
        note: note.clone(),
        updated_at: 7,
    };
    let json = serde_json::to_value(&whole).unwrap();
    // All that an older version reads.
    assert!(json["note"].as_str().unwrap().len() <= 4096);
    assert!(json["passage"].as_str().unwrap().len() <= 4096);
    assert_eq!(
        serde_json::from_value::<SavedItem>(json.clone()).unwrap(),
        whole
    );
    let mut old = json;
    for rest in ["note_rest", "passage_rest"] {
        old.as_object_mut().unwrap().remove(rest);
    }
    let cut: SavedItem = serde_json::from_value(old).unwrap();
    let mut here = vec![cut.clone()];
    assert!(merge_saved_items(
        &mut here,
        std::slice::from_ref(&whole),
        None
    ));
    assert_eq!(here, [whole]);
    assert!(!merge_saved_items(&mut here, &[cut], None));

    let columns = CustomColumnsSync {
        values: BTreeMap::from([(
            id('b'),
            BTreeMap::from([("c".into(), note.clone()), ("d".into(), "x".into())]),
        )]),
        ..Default::default()
    };
    let json = serde_json::to_value(&columns).unwrap();
    assert!(json["values"][id('b')]["c"].as_str().unwrap().len() <= 4096);
    assert_eq!(
        serde_json::from_value::<CustomColumnsSync>(json).unwrap(),
        columns
    );
}

#[test]
fn the_end_of_a_book_counts_on_the_other_device() {
    let place = |finished| Place {
        locator: BookPosition {
            spine: 9,
            source: 120,
        },
        revision: id('1'),
        base: None,
        passage: None,
        history: Vec::new(),
        updated_at: 0,
        finished,
        progress_bps: None,
    };
    let (at_end, before) = (place(true), place(false));
    assert_eq!(compare_places(Some(&before), &at_end), PlaceChange::Apply);
    assert_eq!(compare_places(Some(&at_end), &before), PlaceChange::Older);
    assert_eq!(compare_places(Some(&at_end), &at_end), PlaceChange::Same);

    // Older versions say nothing of it and are sent nothing new before the end.
    let json = serde_json::to_string(&before).unwrap();
    assert!(!json.contains("finished"));
    assert!(!json.contains("progress_bps"));
    assert_eq!(serde_json::from_str::<Place>(&json).unwrap(), before);
}

#[test]
fn reduce_remote_places_picks_single_winner_across_multiple_devices() {
    let mk = |rev: char, base: Option<char>, spine: u32, updated_at: u64| Place {
        locator: BookPosition { spine, source: 10 },
        revision: id(rev),
        base: base.map(id),
        passage: None,
        history: base.into_iter().map(id).collect(),
        updated_at,
        finished: false,
        progress_bps: Some((spine * 1000) as u16),
    };
    let older = mk('1', None, 2, 1_000);
    let newer = mk('2', Some('1'), 5, 2_000);
    let stale = mk('0', None, 1, 500);

    // New device with no local place receives 3 remotes -> picks only `newer`.
    let reduced = reduce_remote_places(
        None,
        false,
        0,
        [("old", &older), ("new", &newer), ("stale", &stale)],
    );
    assert_eq!(
        reduced.winner.map(|(d, p)| (d, p.locator.spine)),
        Some(("new", 5))
    );
    assert!(reduced.conflicts.is_empty());

    // Reset watermark newer than `older` ignores `older` and still applies `newer`.
    let reduced = reduce_remote_places(None, false, 1_500, [("old", &older), ("new", &newer)]);
    assert_eq!(reduced.winner.map(|(d, _)| d), Some("new"));

    // Untimestamped conflict with local stays reported unless superseded by a descendant.
    let local = mk('a', None, 3, 0);
    let untimed = mk('b', None, 4, 0);
    let reduced = reduce_remote_places(Some(&local), false, 0, [("other", &untimed)]);
    assert!(reduced.winner.is_none());
    assert_eq!(reduced.conflicts.len(), 1);
    assert_eq!(reduced.conflicts[0].0, "other");
}

#[test]
fn saved_items_and_sessions_validate() {
    let offer = Offer {
        id: id('b'),
        title: "雾渡".into(),
        filename: "wudu.epub".into(),
        format: BookFormat::Epub,
        bytes: None,
        place: None,
        options: None,
        shelf: None,
        saved_items: Some(vec![SavedItem {
            id: "saved-1".into(),
            spine: 0,
            start: 10,
            end: 18,
            passage: Some("渡口就只剩下".into()),
            note: "opening scene".into(),
            updated_at: 1_700_000_000_000,
        }]),
        audio_files: vec![
            AudioFileOffer {
                path: "native/0.mp3".into(),
                bytes: 4096,
            },
            AudioFileOffer {
                path: "native/0.json".into(),
                bytes: 1024,
            },
            AudioFileOffer {
                path: "0123456789abcdef.opus".into(),
                bytes: 2048,
            },
            AudioFileOffer {
                path: "profiles/0123456789abcdef.json".into(),
                bytes: 256,
            },
            AudioFileOffer {
                path: "imported-voice.json".into(),
                bytes: 256,
            },
        ],
        analysis: None,
        added_at: 1_700_000_000_000,
    };
    assert!(validate_offers(std::slice::from_ref(&offer)).is_ok());
    assert!(!is_valid_audio_rel_path("../escape.mp3"));
    assert!(!is_valid_audio_rel_path("native/01.mp3"));
    assert!(!is_valid_audio_rel_path("profiles/nothex.json"));
    assert!(PeerSyncPrefs::default().book_files);
    assert!(PeerSyncPrefs::default().audio);
    assert!(PeerSyncPrefs::default().lastingtales);
    assert!(PeerSyncPrefs::default().theme);
    assert!(PeerSyncPrefs::default().dict_enabled);

    let sess = SyncSession {
        lang: None,
        id: "uuid-sess-1".into(),
        book_id: id('b'),
        book_title: "雾渡".into(),
        korean: false,
        day_epoch: 20_500,
        started_secs: 1_770_000_000,
        ended_secs: 1_770_000_180,
        read_secs: 180,
        read_chars: 650,
        listen_secs: 0,
        listen_chars: 0,
        page_turns: 6,
        audio_secs_ms: 0,
        audio_chars: 0,
        start_progress_bps: Some(1_250),
        end_progress_bps: Some(1_600),
    };
    assert!(validate_sessions(std::slice::from_ref(&sess)).is_ok());
    // Out-of-range progress basis points (>10_000) must be rejected.
    let mut bad_prog = sess.clone();
    bad_prog.end_progress_bps = Some(10_001);
    assert!(validate_sessions(&[bad_prog]).is_err());
    // Duplicate session IDs must be rejected with a specific reason.
    let dup_err = validate_sessions(&[sess.clone(), sess.clone()]).unwrap_err();
    assert!(dup_err.contains("duplicate"), "unexpected err: {dup_err}");

    // Oversized UTF-8 book_title (>512 bytes) must be rejected.
    let mut long_title = sess.clone();
    long_title.book_title = "天".repeat(171); // 513 UTF-8 bytes
    let title_err = validate_sessions(&[long_title]).unwrap_err();
    assert!(title_err.contains("title"), "unexpected err: {title_err}");

    // Out-of-range audio totals must be rejected (parity with Android).
    let mut huge_audio = sess;
    huge_audio.audio_secs_ms = 86_400_000 * 7 + 1;
    let audio_err = validate_sessions(&[huge_audio]).unwrap_err();
    assert!(audio_err.contains("totals"), "unexpected err: {audio_err}");
}

#[test]
fn persistent_tracker_and_custom_columns_validate() {
    let mut values = BTreeMap::new();
    values.insert(
        id('a'),
        BTreeMap::from([("col1".to_owned(), "5".to_owned())]),
    );
    let settings = PortableSettings {
        tracker: Some(TrackerSyncSettings {
            daily_goal_minutes: 30,
            daily_goal_chars: 5000,
            idle_minutes: 3,
            day_start_hour: 4,
            week_start_day: Some(6),
            auto_start: true,
            goal_listening: true,
            speed_audio: true,
            session_summary_popup: false,
            session_merge_gap_minutes: Some(30),
            reminders: Some(ReminderSync {
                on: true,
                aloud: false,
                cat: Some("tuxedo".into()),
                eyes_on: true,
                eyes_mins: 25,
                posture_on: false,
                posture_mins: 35,
                water_on: true,
                water_mins: 55,
            }),
        }),
        custom_columns: Some(CustomColumnsSync {
            columns: vec![CustomColumnDefSync {
                id: "col1".into(),
                name: "Rating".into(),
                kind: "rating".into(),
                created_at: 1_700_000_000_000,
                ..Default::default()
            }],
            values,
            updated: BTreeMap::from([(
                id('a'),
                BTreeMap::from([("col1".to_owned(), 1_700_000_000_000)]),
            )]),
            deleted_columns: BTreeMap::from([(
                canonical_column_key("text", "OldCol"),
                1_700_000_000_500,
            )]),
        }),
        skip_hapax: Some(true),
        ..Default::default()
    };
    assert!(validate_settings(&settings).is_ok());
    assert!(select_settings(&settings, PeerSyncPrefs::default().settings_choice()).is_err());
    assert!(
        select_settings(
            &settings,
            SettingsChoice {
                tracker: true,
                custom_columns: true,
                skip_hapax: true,
                ..Default::default()
            }
        )
        .is_ok()
    );
    assert_eq!(
        persistent_auth_message("sync", "peer1", "desk1", 1234, "abcd"),
        "yedu-lan-v1|sync|peer1|desk1|1234|abcd"
    );

    // idle_minutes = 0 and session_merge_gap_minutes = 0 / 120 are valid; > 120 is rejected and sanitized.
    let mut off = settings.clone();
    off.tracker.as_mut().unwrap().idle_minutes = 0;
    off.tracker.as_mut().unwrap().session_merge_gap_minutes = Some(0);
    assert!(validate_settings(&off).is_ok());

    let mut max_gap = settings.clone();
    max_gap.tracker.as_mut().unwrap().session_merge_gap_minutes = Some(120);
    assert!(validate_settings(&max_gap).is_ok());

    let mut too_large = settings.clone();
    too_large
        .tracker
        .as_mut()
        .unwrap()
        .session_merge_gap_minutes = Some(121);
    assert!(validate_settings(&too_large).is_err());
    sanitize_settings(&mut too_large);
    assert_eq!(
        too_large
            .tracker
            .as_ref()
            .unwrap()
            .session_merge_gap_minutes,
        Some(120)
    );
}

#[test]
fn default_choice_is_cut_down_to_what_was_offered() {
    let offered = PortableSettings {
        skip_hapax: Some(true),
        dictionaries: Some(DictionaryConfig {
            ordered_titles: vec!["CC-CEDICT".into()],
            enabled_titles: Vec::new(),
        }),
        ..Default::default()
    };
    let wanted = PeerSyncPrefs::default().settings_choice();
    assert!(select_settings(&offered, wanted).is_err());
    let cut = wanted.and(offered.offered());
    assert_eq!(
        cut,
        SettingsChoice {
            skip_hapax: true,
            dict_order: true,
            dict_enabled: true,
            ..Default::default()
        }
    );
    assert!(select_settings(&offered, cut).is_ok());
    // Every category is checked, the newest ones too.
    let newest = SettingsChoice {
        tts_prefs: true,
        ..Default::default()
    };
    assert!(select_settings(&offered, newest).is_err());
}

#[test]
fn studied_languages_round_trip_and_select() {
    let settings = PortableSettings {
        studied_languages: Some(vec!["zh".into(), "ja".into()]),
        updated_at: BTreeMap::from([("studied_languages".into(), 1_700_000_000_000)]),
        ..Default::default()
    };
    assert!(settings.any());
    assert!(
        select_settings(
            &settings,
            SettingsChoice {
                studied_languages: true,
                ..Default::default()
            }
        )
        .is_ok()
    );
    assert!(
        select_settings(
            &PortableSettings::default(),
            SettingsChoice {
                studied_languages: true,
                ..Default::default()
            }
        )
        .is_err()
    );
    let json = serde_json::to_string(&settings).unwrap();
    let back: PortableSettings = serde_json::from_str(&json).unwrap();
    assert_eq!(back, settings);
}

#[test]
fn vocabulary_settings_validate_and_select() {
    let mut settings = PortableSettings {
        vocabulary: Some(VocabularyConfig {
            hsk2025: vec![1, 2],
            marked_zh: vec!["渡口".into()],
            lists: vec![VocabularyListSync {
                lang: None,
                name: "Travel".into(),
                korean: false,
                words: vec!["灯笼".into()],
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    assert!(validate_settings(&settings).is_ok());
    assert!(
        select_settings(
            &settings,
            SettingsChoice {
                vocabulary: true,
                ..Default::default()
            }
        )
        .is_ok()
    );
    let book = ReadBookSync {
        id: "ab".repeat(32),
        title: "美人剑".into(),
        read: 100,
        percent: 90,
        min_count: 10,
        words: vec!["江湖".into()],
        ..Default::default()
    };
    settings.vocabulary.as_mut().unwrap().read_books = vec![book.clone()];
    settings.vocabulary.as_mut().unwrap().lookups = vec![LookupSync {
        word: "渡口".into(),
        count: 2,
        first: 5,
        last: 9,
        ..Default::default()
    }];
    assert!(validate_settings(&settings).is_ok());
    settings.vocabulary.as_mut().unwrap().read_books[0].id = "not-a-hash".into();
    assert!(validate_settings(&settings).is_err());
    settings.vocabulary = None;
    assert!(
        select_settings(
            &settings,
            SettingsChoice {
                vocabulary: true,
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn unchanged_read_marks_repair_across_on_first_sync_and_survive_cache_misses() {
    let mut desktop = VocabularyConfig::default();
    for (id, word) in [("ab", "一"), ("cd", "二")] {
        desktop.read_books.push(ReadBookSync {
            id: id.repeat(32),
            read: 30,
            percent: 90,
            min_count: 10,
            words: vec![word.into()],
            ..Default::default()
        });
    }
    let mut reader = desktop.clone();
    let a = vec![("共同".to_owned(), 6)];
    let b = vec![("共同".to_owned(), 4)];
    let words = hanstat_reading_core::known::across_books(&[(&a, &[]), (&b, &[])], 10, true);
    desktop.across.insert(
        "zh".into(),
        AcrossSync {
            words,
            ..Default::default()
        },
    );
    let wire = |v: &VocabularyConfig| -> VocabularyConfig {
        serde_json::from_slice(&serde_json::to_vec(v).unwrap()).unwrap()
    };
    let legacy = wire(&reader);
    assert!(reader.merge(&wire(&desktop)));
    assert_eq!(reader.across["zh"].words, ["共同"]);
    assert!(!reader.merge(&legacy));
    assert!(!reader.merge(&desktop));
    assert!(!desktop.merge(&reader));
    let mut empty = AcrossSync::default();
    empty.meta.min_count = 10;
    empty.meta.fold = true;
    assert_eq!(
        empty.clone().refresh(reader.across["zh"].clone(), 2).words,
        ["共同"]
    );
    let mut full = reader.across["zh"].clone();
    full.meta = AcrossMeta {
        profiles: 2,
        min_count: 10,
        fold: true,
    };
    assert_eq!(empty.clone().refresh(full.clone(), 2), full);
    empty.meta.min_count = 11;
    assert_eq!(empty.clone().refresh(full.clone(), 2), full);
    empty.meta.profiles = 2;
    assert!(empty.refresh(full, 2).words.is_empty());

    // A changed opt-out invalidates the cached result in either direction.
    let mut changed = legacy.clone();
    changed.read_books[0].read += 1;
    changed.read_books[0].words.clear();
    changed.read_books[0].no_words = true;
    assert!(reader.merge(&changed));
    assert!(reader.across.is_empty());
    changed.merge(&desktop);
    assert!(changed.across.is_empty());
}

#[test]
fn upgraded_twenty_nine_book_library_repairs_in_either_direction() {
    let mut partial = VocabularyConfig::default();
    for i in 0..29 {
        partial.read_books.push(ReadBookSync {
            id: format!("{i:064x}"),
            read: 100,
            percent: 90,
            min_count: 10,
            words: (i..17_166).step_by(29).map(|j| format!("单{j}")).collect(),
            ..Default::default()
        });
    }
    let mut full = partial.clone();
    full.across.insert(
        "zh".into(),
        AcrossSync {
            words: (0..11_051).map(|j| format!("合{j}")).collect(),
            ..Default::default()
        },
    );
    let mut settings = PortableSettings {
        vocabulary: Some(full.clone()),
        ..Default::default()
    };
    assert!(clean_settings(&mut settings).is_empty());
    validate_settings(&settings).unwrap();
    let extra = crate::dropbox::DeviceExtraState {
        vocabulary: settings.vocabulary,
        ..Default::default()
    };
    let json = serde_json::to_vec(&extra).unwrap();
    let main = crate::dropbox::DeviceCloudState {
        version: crate::dropbox::STATE_VERSION,
        device_id: "desk_01".into(),
        ..Default::default()
    };
    let (state, notes) =
        crate::dropbox::read_device_state(&serde_json::to_vec(&main).unwrap(), Some(&json))
            .unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let rich = state.settings.vocabulary.unwrap();
    assert!(!full.merge(&partial));
    partial.read_books.reverse();
    assert!(partial.merge(&rich));
    let learned: BTreeSet<_> = partial
        .read_books
        .iter()
        .flat_map(|b| &b.words)
        .chain(&partial.across["zh"].words)
        .collect();
    assert_eq!(learned.len(), 28_217);
    assert!(!partial.merge(&rich));
    assert!(!full.merge(&partial));
}

#[test]
fn same_time_removals_win_in_both_directions() {
    let mut a = VocabularyConfig {
        hsk2025: vec![1],
        level_states: BTreeMap::from([("hsk2025:1".into(), 10)]),
        marked_zh: vec!["花".into()],
        word_states: BTreeMap::from([(
            "zh".into(),
            BTreeMap::from([(
                "花".into(),
                VocabWordMark {
                    at: 10,
                    status: VocabWordStatus::Known,
                },
            )]),
        )]),
        ..Default::default()
    };
    let mut b = a.clone();
    b.hsk2025.clear();
    b.marked_zh.clear();
    b.level_states.insert("hsk2025:1".into(), -10);
    b.word_states
        .get_mut("zh")
        .unwrap()
        .get_mut("花")
        .unwrap()
        .status = VocabWordStatus::Removed;
    let old = a.clone();
    a.merge(&b);
    b.merge(&old);
    assert_eq!(a, b);
    assert!(a.hsk2025.is_empty() && a.marked_zh.is_empty());
}

#[test]
fn shelf_placeholders_and_same_second_edits_converge() {
    let placeholder = ReadBookSync {
        id: "ab".repeat(32),
        no_words: true,
        read: 300,
        ..Default::default()
    };
    let mark = ReadBookSync {
        read: 100,
        percent: 90,
        min_count: 10,
        no_words: false,
        words: vec!["花".into()],
        ..placeholder.clone()
    };
    let mut a = vec![placeholder.clone()];
    let mut b = vec![mark.clone()];
    assert!(ReadBookSync::merge(&mut a, &b));
    assert!(!ReadBookSync::merge(&mut b, &[placeholder]));
    assert_eq!(a, b);
    let mut c = vec![ReadBookSync {
        words: vec!["雪".into()],
        ..mark
    }];
    let old = a.clone();
    ReadBookSync::merge(&mut a, &c);
    ReadBookSync::merge(&mut c, &old);
    assert_eq!(a, c);
}

#[test]
fn read_books_and_lookups_merge_idempotently() {
    let id = "cd".repeat(32);
    let old = ReadBookSync {
        id: id.clone(),
        read: 100,
        words: vec!["一".into()],
        started: Some(20_000),
        finished: Some(20_005),
        ..Default::default()
    };
    let newer = ReadBookSync {
        id: id.clone(),
        read: 200,
        words: vec!["二".into()],
        ..Default::default()
    };
    let mut local = vec![old.clone()];
    assert!(ReadBookSync::merge(
        &mut local,
        std::slice::from_ref(&newer)
    ));
    assert_eq!(local[0].words, ["二"]);
    // The later mark had no dates: the earlier one's are kept.
    assert_eq!(local[0].started, Some(20_000));
    assert!(!ReadBookSync::merge(
        &mut local,
        std::slice::from_ref(&newer)
    ));
    // An older mark arriving later changes nothing.
    assert!(!ReadBookSync::merge(&mut local, &[old]));
    let other = ReadBookSync {
        id: "ef".repeat(32),
        read: 1,
        ..Default::default()
    };
    assert!(ReadBookSync::merge(&mut local, &[other]));
    assert_eq!(local.len(), 2);

    let a = LookupSync {
        word: "渡口".into(),
        count: 3,
        first: 10,
        last: 50,
        book: "x".into(),
        ..Default::default()
    };
    let b = LookupSync {
        word: "渡口".into(),
        count: 2,
        first: 5,
        last: 60,
        book: "y".into(),
        ..Default::default()
    };
    let m = a.merged(&b);
    assert_eq!((m.count, m.first, m.last, m.book.as_str()), (3, 5, 60, "y"));
    assert_eq!(m.merged(&b), m);
    assert_eq!(b.merged(&a), m);
}

#[test]
fn danmei_wordlist_and_code_parsing() {
    assert_eq!(DANMEI_WORDS.len(), 256);
    let mut seen = BTreeSet::new();
    for &w in &DANMEI_WORDS {
        assert!(
            (3..=6).contains(&w.len()),
            "word {w:?} outside 3..=6 letter bound"
        );
        assert!(
            w.bytes().all(|b| b.is_ascii_lowercase()),
            "word {w:?} is not lowercase ASCII"
        );
        assert!(seen.insert(w), "duplicate danmei word: {w}");
    }
    let canonical = format_danmei_code([32, 33, 0]);
    assert_eq!(canonical, "jade-lotus-shizun");
    assert_eq!(display_danmei_code(&canonical), "jade · lotus · shizun");
    assert_eq!(
        parse_danmei_code("  JADE   lotus · Shizun ").unwrap(),
        "jade-lotus-shizun"
    );
    let typo = parse_danmei_code("jade louts shizun").unwrap_err();
    assert!(typo.contains("lotus"), "expected suggestion, got: {typo}");
    assert!(parse_danmei_code("jade lotus").is_err());
}

#[test]
fn shared_saved_items_custom_columns_and_lastingtales_merges() {
    let book = id('a');
    let item = SavedItem {
        id: "s1".into(),
        spine: 0,
        start: 10,
        end: 20,
        passage: Some("渡口".into()),
        note: String::new(),
        updated_at: 1000,
    };
    let mut saved = vec![item.clone()];
    let edited = SavedItem {
        note: "ferry".into(),
        updated_at: 2000,
        ..item
    };
    assert!(merge_saved_items(&mut saved, &[edited], None));
    assert_eq!(saved[0].note, "ferry");
    let del = BTreeMap::from([("s1".to_owned(), 3000)]);
    assert!(merge_saved_items(&mut saved, &[], Some(&del)));
    assert!(saved.is_empty());

    let mut cols = CustomColumnsSync {
        columns: vec![CustomColumnDefSync {
            id: "c1".into(),
            name: "Rating".into(),
            kind: "rating".into(),
            created_at: 100,
            ..Default::default()
        }],
        values: BTreeMap::from([(book.clone(), BTreeMap::from([("c1".into(), "4".into())]))]),
        updated: BTreeMap::from([(book.clone(), BTreeMap::from([("c1".into(), 1000)]))]),
        deleted_columns: BTreeMap::new(),
    };
    let inc_cols = CustomColumnsSync {
        columns: vec![CustomColumnDefSync {
            id: "other-id".into(),
            name: "rating".into(),
            kind: "rating".into(),
            created_at: 150,
            ..Default::default()
        }],
        values: BTreeMap::from([(
            book.clone(),
            BTreeMap::from([("other-id".into(), "5".into())]),
        )]),
        updated: BTreeMap::from([(book.clone(), BTreeMap::from([("other-id".into(), 2000)]))]),
        deleted_columns: BTreeMap::new(),
    };
    assert!(cols.merge(&inc_cols));
    assert_eq!(cols.columns.len(), 1);
    assert_eq!(cols.values[&book]["c1"], "5");

    let mut lt = LastingTalesSync::default();
    let inc_lt = LastingTalesSync {
        links: BTreeMap::from([(
            book.clone(),
            LastingTalesLinkSync {
                media_id: "m1".into(),
                journey_id: Some("j1".into()),
                title: "T".into(),
                media_type: "web_novel".into(),
                last_posted_progress: Some(12),
                updated_at: 1000,
                ..Default::default()
            },
        )]),
        post_mode: Some("on_book_close".into()),
        settings_updated_at: 500,
        ..Default::default()
    };
    assert!(lt.merge(&inc_lt));
    assert_eq!(lt.links[&book].last_posted_progress, Some(12));
    assert_eq!(lt.post_mode.as_deref(), Some("on_book_close"));
}

#[test]
fn start_days_merge() {
    let book = "a".repeat(64);
    let of = |day, at| GoalHistorySync {
        book_started: BTreeMap::from([(book.clone(), BookStartedMark { day, at })]),
        ..Default::default()
    };
    let merged = |mut a: GoalHistorySync, b: &GoalHistorySync| {
        a.merge(b);
        a.book_started[&book].day
    };
    // Tracking began on two devices before they met: the earlier day, whoever asks.
    assert_eq!(merged(of(Some(9), 1), &of(Some(5), 1)), Some(5));
    assert_eq!(merged(of(Some(5), 1), &of(Some(9), 1)), Some(5));
    // A day given by hand, or taking it away, stands over those.
    assert_eq!(merged(of(Some(5), 1), &of(Some(9), 1000)), Some(9));
    assert_eq!(merged(of(None, 1000), &of(Some(5), 1)), None);
    assert!(of(Some(5), 1).any());
}

#[test]
fn pairing_uri_suggestions_receipt_and_vocab_merge() {
    assert_eq!(
        danmei_suggestions("shi", 5),
        vec!["shizun", "shidi", "shifu", "ship"]
    );
    assert_eq!(
        danmei_suggestions("jade lotus shizun", 5),
        Vec::<&str>::new()
    );
    assert_eq!(apply_danmei_suggestion("jade lot", "lotus"), "jade lotus ");
    assert_eq!(
        apply_danmei_suggestion("jade lotus shi", "shizun"),
        "jade lotus shizun"
    );

    assert!(is_private_ipv4("192.168.1.42"));
    assert!(is_private_ipv4("10.0.0.1"));
    assert!(is_private_ipv4("172.16.0.5"));
    assert!(!is_private_ipv4("8.8.8.8"));
    assert!(!is_private_ipv4("192.168.01.1"));

    let cert = id('a');
    let token = id('b');
    let uri = format!(
        "yedu://pair?v=1&host=192.168.1.9&port=41836&cert={cert}&token={token}&expires=2000"
    );
    let parsed = parse_pairing_uri(&uri, 1000).unwrap();
    assert_eq!(parsed.host, "192.168.1.9");
    assert_eq!(parsed.port, 41836);
    assert!(parse_pairing_uri(&uri, 2000).is_err());

    let agreed = vec![Choice {
        id: id('c'),
        file: true,
        place: true,
        options: false,
        shelf: false,
        saved_items: false,
        audio_files: Vec::new(),
        analysis: false,
    }];
    let mut receipt = Receipt {
        stored: vec![id('c'), id('c'), id('d')],
        options: vec![id('c')],
        settings: SettingsChoice {
            theme: true,
            ..Default::default()
        },
        sessions: 5,
        ..Default::default()
    };
    clean_receipt(&mut receipt, &agreed, SettingsChoice::default(), 2);
    assert_eq!((receipt.stored, receipt.sessions), (vec![id('c')], 2));
    assert!(receipt.options.is_empty() && !receipt.settings.any());

    let mut v1 = VocabularyConfig {
        marked_zh: vec!["渡口".into(), "星河".into()],
        names_zh: vec!["魏无羡".into()],
        ..Default::default()
    };
    let v2 = VocabularyConfig {
        unknown_zh: vec!["星河".into()],
        names_zh: vec!["蓝忘机".into()],
        ..Default::default()
    };
    assert!(v1.merge(&v2));
    assert_eq!(v1.marked_zh, vec!["渡口"]);
    assert_eq!(v1.unknown_zh, vec!["星河"]);
    assert_eq!(v1.names_zh, vec!["魏无羡", "蓝忘机"]);
}

#[test]
fn vocabulary_langs_and_lookup_lang_merge() {
    let mut a = VocabularyConfig::default();
    a.langs.insert(
        "ja".into(),
        VocabLangSync {
            levels: vec![5],
            marked: vec!["猫".into(), "犬".into()],
            names: vec!["太郎".into()],
            ..Default::default()
        },
    );
    let mut b = VocabularyConfig::default();
    b.langs.insert(
        "ja".into(),
        VocabLangSync {
            levels: vec![4],
            unknown: vec!["犬".into()],
            taken_back: vec!["本".into()],
            ..Default::default()
        },
    );
    b.langs.insert(
        "de".into(),
        VocabLangSync {
            marked: vec!["Haus".into()],
            ..Default::default()
        },
    );
    assert!(a.merge(&b));
    let ja = a.langs.get("ja").unwrap();
    assert_eq!(ja.levels, vec![4, 5]);
    assert_eq!(ja.marked, vec!["猫"]);
    assert_eq!(ja.unknown, vec!["犬"]);
    assert_eq!(ja.names, vec!["太郎"]);
    assert_eq!(ja.taken_back, vec!["本"]);
    assert_eq!(a.langs.get("de").unwrap().marked, vec!["Haus"]);

    // Legacy peer lookup (lang: None) merged with newer peer lookup (lang: Some(De)) keeps Some(De).
    let legacy = LookupSync {
        word: "Haus".into(),
        korean: false,
        lang: None,
        count: 2,
        first: 100,
        last: 200,
        book: "b1".into(),
    };
    let newer = LookupSync {
        word: "Haus".into(),
        korean: false,
        lang: Some(Lang::De),
        count: 3,
        first: 90,
        last: 250,
        book: "b2".into(),
    };
    let merged = legacy.merged(&newer);
    assert_eq!(merged.lang, Some(Lang::De));
    assert!(!merged.korean);
    assert_eq!(merged.count, 3);
}

#[test]
fn scalar_lww_untouched_remote_never_overwrites_local() {
    assert!(!should_apply_scalar_setting(0, 0));
    assert!(should_apply_scalar_setting(0, 1000));
    assert!(!should_apply_scalar_setting(5000, 0));
    assert!(!should_apply_scalar_setting(5000, 4999));
    assert!(!should_apply_scalar_setting(5000, 5000));
    assert!(should_apply_scalar_setting(5000, 5001));
    assert!(should_apply_book_setting(true, 0, 0));
    assert!(!should_apply_book_setting(false, 0, 0));
    assert!(!should_apply_book_setting(true, 5000, 0));
}

#[test]
fn vocabulary_removals_and_unknown_to_known_propagate_with_tombstones() {
    let mut device_a = VocabularyConfig {
        hsk2025: vec![1, 2],
        marked_zh: vec!["渡口".into()],
        unknown_zh: vec![],
        level_states: BTreeMap::from([("hsk2025:3".into(), -2000)]),
        word_states: BTreeMap::from([(
            "zh".into(),
            BTreeMap::from([(
                "渡口".into(),
                VocabWordMark {
                    status: VocabWordStatus::Known,
                    at: 3000,
                },
            )]),
        )]),
        lookup_removed: BTreeMap::from([(lookup_key("星河", Lang::Zh), 500_000)]),
        ..Default::default()
    };
    // Device B is an older/unsynced peer still holding HSK 3, 渡口 in unknown_zh, and forgotten lookup 星河.
    let device_b = VocabularyConfig {
        hsk2025: vec![1, 2, 3],
        unknown_zh: vec!["渡口".into()],
        lookups: vec![LookupSync {
            word: "星河".into(),
            count: 4,
            first: 100,
            last: 400, // 400s = 400_000ms <= 500_000ms tombstone
            ..Default::default()
        }],
        ..Default::default()
    };
    device_a.merge(&device_b);
    assert_eq!(device_a.hsk2025, vec![1, 2]); // HSK 3 stays unchecked
    assert_eq!(device_a.marked_zh, vec!["渡口"]); // Unknown -> Known wins!
    assert!(device_a.unknown_zh.is_empty());
    assert!(device_a.lookups.is_empty()); // Forgotten lookup does not resurrect!

    // Merging A back into B propagates every removal & Unknown->Known transition to B.
    let mut b_copy = device_b.clone();
    assert!(b_copy.merge(&device_a));
    assert_eq!(b_copy.hsk2025, vec![1, 2]);
    assert_eq!(b_copy.marked_zh, vec!["渡口"]);
    assert!(b_copy.unknown_zh.is_empty());
    assert!(b_copy.lookups.is_empty());
}

#[test]
fn custom_column_rename_deduplicates_and_unicode_case_matches() {
    let book = id('a');
    let mut a = CustomColumnsSync {
        columns: vec![CustomColumnDefSync {
            id: "1".into(),
            name: "Übersetzung".into(),
            kind: "text".into(),
            created_at: 100,
            uid: "uid-1".into(),
            renamed_at: 0,
        }],
        values: BTreeMap::from([(book.clone(), BTreeMap::from([("1".into(), "Good".into())]))]),
        updated: BTreeMap::from([(book.clone(), BTreeMap::from([("1".into(), 1000)]))]),
        deleted_columns: BTreeMap::new(),
    };
    // Peer renamed "Übersetzung" -> "Translation" and emitted legacy old-name tombstone.
    let b = CustomColumnsSync {
        columns: vec![CustomColumnDefSync {
            id: "col-1".into(),
            name: "Translation".into(),
            kind: "text".into(),
            created_at: 100,
            uid: "uid-1".into(),
            renamed_at: 2000,
        }],
        values: BTreeMap::from([(
            book.clone(),
            BTreeMap::from([("col-1".into(), "Great".into())]),
        )]),
        updated: BTreeMap::from([(book.clone(), BTreeMap::from([("col-1".into(), 2500)]))]),
        deleted_columns: BTreeMap::from([(canonical_column_key("text", "Übersetzung"), 2000)]),
    };
    assert!(a.merge(&b));
    assert_eq!(a.columns.len(), 1);
    assert_eq!(a.columns[0].name, "Translation");
    assert_eq!(a.values[&book]["1"], "Great");
}

#[test]
fn saved_items_content_match_delete_propagates_and_desktop_zero_offset_dedups() {
    let android_item = SavedItem {
        id: "uuid-android".into(),
        spine: 2,
        start: 120,
        end: 135,
        passage: Some("明月松间照".into()),
        note: "poem".into(),
        updated_at: 1000,
    };
    let desktop_item = SavedItem {
        id: "uuid-desktop".into(),
        spine: 2,
        start: 0,
        end: 0,
        passage: Some("明月松间照".into()),
        note: String::new(),
        updated_at: 900,
    };
    let mut local = vec![desktop_item.clone()];
    assert!(merge_saved_items(
        &mut local,
        std::slice::from_ref(&android_item),
        None
    ));
    // Deduplicated into one item with real offsets and canonicalized smaller ID.
    assert_eq!(local.len(), 1);
    assert_eq!((local[0].start, local[0].end), (120, 135));
    assert_eq!(local[0].id, "uuid-android");

    // Deleting via desktop item fingerprint still removes the Android-ID item.
    let mut tombstones = LocalSyncTombstones::default();
    tombstones.record_saved_item_deleted_item(&id('a'), &desktop_item, 5000);
    let del = tombstones.synced.deleted_saved_items.get(&id('a'));
    assert!(merge_saved_items(&mut local, &[android_item], del));
    assert!(local.is_empty());
}

#[test]
fn saved_item_delete_beats_future_skewed_peer_timestamp() {
    let book = id('b');
    let peer_item = SavedItem {
        id: "uuid-fast-clock".into(),
        spine: 1,
        start: 10,
        end: 25,
        passage: Some("清泉石上流".into()),
        note: "skewed".into(),
        updated_at: 90_000,
    };
    let mut tombstones = LocalSyncTombstones::default();
    // Local wall clock is behind the peer's updated_at.
    tombstones.record_saved_item_deleted_item(&book, &peer_item, 80_000);
    let del = tombstones.synced.deleted_saved_items.get(&book);
    let mut local = vec![peer_item.clone()];
    assert!(merge_saved_items(&mut local, &[peer_item], del));
    assert!(local.is_empty());
}

#[test]
fn lastingtales_older_snapshot_never_overwrites_newer_post_mode() {
    let mut local = LastingTalesSync {
        post_mode: Some("on_chapter_finish".into()),
        fetch_journeys_on_start: None,
        settings_updated_at: 5000,
        ..Default::default()
    };
    let older = LastingTalesSync {
        post_mode: Some("manual".into()),
        fetch_journeys_on_start: Some(true),
        settings_updated_at: 1000,
        ..Default::default()
    };
    assert!(local.merge(&older));
    // Older snapshot fills missing fetch_journeys_on_start, but NEVER overwrites newer post_mode!
    assert_eq!(local.post_mode.as_deref(), Some("on_chapter_finish"));
    assert_eq!(local.fetch_journeys_on_start, Some(true));
    assert_eq!(local.settings_updated_at, 5000);
}

#[test]
fn catalogue_duplicate_editions_auto_merge_into_higher_chapter_count_with_rekey() {
    let mut a = CatalogueRegistrySync::default();
    a.entries.insert(
        "jjwxc:12345".into(),
        CatalogueEntrySync {
            book_id: id('1'),
            chapter_count: 50,
            has_audio: false,
            updated_at: 2000,
            options_json: String::new(),
        },
    );
    let mut b = CatalogueRegistrySync::default();
    b.entries.insert(
        "jjwxc:12345".into(),
        CatalogueEntrySync {
            book_id: id('2'),
            chapter_count: 85,
            has_audio: false,
            updated_at: 1500,
            options_json: String::new(),
        },
    );
    let (changed, rekeys) = a.merge_with_rekeys(&b);
    assert!(changed);
    assert_eq!(a.entries["jjwxc:12345"].book_id, id('2'));
    assert_eq!(rekeys, vec![(id('1'), id('2'))]);
}

#[test]
fn form_factor_layout_scoping_and_new_sync_categories_round_trip() {
    let mut prefs = PeerSyncPrefs {
        vocabulary: false,
        book_files: false,
        reading_plan: false,
        saved_words: false,
        ..Default::default()
    };
    prefs.migrate_to_v3(1);
    // Existing OFF toggles strictly preserved (Decision D2); new v3 defaults enabled.
    assert!(!prefs.vocabulary);
    assert!(!prefs.book_files);
    assert!(prefs.reading_plan);
    assert!(prefs.saved_words);
    assert!(!prefs.sync_layout_across_form_factors);
    assert!(!prefs.custom_fonts);
    assert!(!prefs.vn_backgrounds);
    assert!(!prefs.dict_bundles);
    assert!(!prefs.mascot_sound);
    assert!(!prefs.column_layout);
    assert!(!prefs.shortcuts);

    let mut settings = PortableSettings {
        form_factor: Some("mobile".into()),
        layout_by_form: BTreeMap::from([(
            "mobile".into(),
            FormFactorLayoutSettings {
                font_size: 20,
                margins_hundredths: 60,
                spread: false,
                line_spacing_hundredths: 160,
                paragraph_spacing_hundredths: Some(60),
                continuous_scroll: true,
            },
        )]),
        saved_words: Some(SavedWordsSync {
            items: vec![SavedWordSync {
                word: "渡口".into(),
                book_id: id('a'),
                fields_json: r#"{"reading":"dùkǒu"}"#.into(),
                updated_at: 1000,
            }],
            deleted: BTreeMap::new(),
        }),
        ..Default::default()
    };
    sanitize_settings(&mut settings);
    assert!(validate_settings(&settings).is_ok());
    let json = serde_json::to_string(&settings).unwrap();
    let back: PortableSettings = serde_json::from_str(&json).unwrap();
    assert_eq!(back, settings);
}

#[test]
fn backward_compat_old_v1_device_state_deserializes_cleanly() {
    let legacy_json = r#"{
            "direction": {"vertical": false, "spread": true},
            "typography": {"sans_default": false, "font_size": 20, "line_spacing_hundredths": 170, "margins_hundredths": 100},
            "vocabulary": {"hsk2025": [1, 2], "marked_zh": ["你好"]}
        }"#;
    let parsed: PortableSettings = serde_json::from_str(legacy_json).unwrap();
    assert!(validate_settings(&parsed).is_ok());
    assert!(parsed.layout_by_form.is_empty());
    assert!(parsed.reading_plan.is_none());
    assert!(parsed.saved_words.is_none());
}

#[test]
fn lan_asset_offers_validate_and_remain_backward_compatible() {
    let valid = vec![
        AssetOffer {
            kind: "font".into(),
            name: "LXGWWenKai.ttf".into(),
            bytes: 4096,
            ..Default::default()
        },
        AssetOffer {
            kind: "vn_bg".into(),
            name: "local-1234abcd.jpg".into(),
            bytes: 8192,
            ..Default::default()
        },
        AssetOffer {
            kind: "goal_sound".into(),
            name: "goal-sound.opus".into(),
            bytes: 2048,
            ..Default::default()
        },
    ];
    assert!(validate_assets(&valid).is_ok());
    let picked = select_assets(&valid, &["font/LXGWWenKai.ttf".into()]).unwrap();
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].bytes, 4096);

    // Path traversal and unknown kinds are rejected.
    let bad_traversal = vec![AssetOffer {
        kind: "font".into(),
        name: "../evil.ttf".into(),
        bytes: 100,
        ..Default::default()
    }];
    assert!(validate_assets(&bad_traversal).is_err());
    let bad_kind = vec![AssetOffer {
        kind: "exe".into(),
        name: "a.bin".into(),
        bytes: 100,
        ..Default::default()
    }];
    assert!(validate_assets(&bad_kind).is_err());

    // Legacy Manifest/Proposal/TransferPlan/Receipt JSON without `assets` fields deserialize cleanly.
    let legacy_manifest: Manifest = serde_json::from_str(r#"{"offers":[]}"#).unwrap();
    assert!(legacy_manifest.assets.is_empty());
    let legacy_proposal: Proposal = serde_json::from_str(r#"{"download":[],"upload":[]}"#).unwrap();
    assert!(legacy_proposal.download_assets.is_empty());
    assert!(legacy_proposal.upload_assets.is_empty());
    let legacy_plan: TransferPlan = serde_json::from_str(r#"{"download":[],"upload":[]}"#).unwrap();
    assert!(legacy_plan.download_assets.is_empty());
    assert!(legacy_plan.upload_assets.is_empty());
    let legacy_receipt: Receipt =
        serde_json::from_str(r#"{"stored":[],"places":[],"errors":[]}"#).unwrap();
    assert_eq!(legacy_receipt.assets, 0);
}

#[test]
fn shortcuts_sync_is_platform_scoped_and_does_not_clobber() {
    // Legacy Android payload putting "android:..." into reader_shortcuts with empty shortcuts
    let legacy_android = ShortcutsSync {
        shortcuts: BTreeMap::new(),
        reader_shortcuts: BTreeMap::from([("android:Next".into(), "22:0".into())]),
        updated_at: 500,
        ..Default::default()
    };
    assert!(legacy_android.effective_desktop().is_none());
    let (a_map, a_ts) = legacy_android.effective_android().unwrap();
    assert_eq!(a_map.get("android:Next").map(String::as_str), Some("22:0"));
    assert_eq!(a_ts, 500);

    // New v4 platform-scoped payload carries both safely
    let v4 = ShortcutsSync {
        desktop_shortcuts: Some(BTreeMap::from([("open".into(), "ctrl-o".into())])),
        desktop_reader_shortcuts: Some(BTreeMap::from([("tts".into(), "k".into())])),
        android_reader_shortcuts: Some(BTreeMap::from([("android:Find".into(), "34:1".into())])),
        desktop_updated_at: 1000,
        android_updated_at: 2000,
        ..Default::default()
    };
    let (dg, dr, dts) = v4.effective_desktop().unwrap();
    assert_eq!(dg.get("open").map(String::as_str), Some("ctrl-o"));
    assert_eq!(dr.get("tts").map(String::as_str), Some("k"));
    assert_eq!(dts, 1000);
    let (ar, ats) = v4.effective_android().unwrap();
    assert_eq!(ar.get("android:Find").map(String::as_str), Some("34:1"));
    assert_eq!(ats, 2000);
}

#[test]
fn deleted_assets_tombstones_merge_and_filter() {
    let mut a = LocalSyncTombstones::default();
    a.record_asset_deleted("font", "LXGWWenKai.ttf", 5000);
    a.record_asset_deleted("dict", "deadbeef01234567.zip", 7000);
    assert!(a.is_local_asset_deleted("font", &["LXGWWenKai.ttf"], 4000));
    assert!(!a.is_local_asset_deleted("font", &["LXGWWenKai.ttf"], 6000));
    assert!(!a.is_local_asset_deleted("font", &["../evil.ttf"], 0));

    let mut b = LocalSyncTombstones::default();
    assert!(b.merge_remote(&a.synced));
    assert!(b.is_local_asset_deleted("dict", &["deadbeef01234567.zip"], 1000));
}

#[test]
fn reading_plan_order_follows_the_last_change() {
    let [a, b, c, k] = ["a", "b", "c", "d"].map(|s| s.repeat(64));
    let lang_of = |id: &str| Some(if id == k { "ko" } else { "zh" }.to_owned());
    let mark = |days, at| ReinforceMark {
        days,
        floor: 85,
        at,
    };
    let v = |x: &[&String]| x.iter().map(|s| (*s).clone()).collect::<Vec<_>>();
    let mut pc = ReadingPlanSync::default();
    assert!(pc.order("zh", lang_of).is_none());
    pc.set_order("zh", &v(&[&b, &a]), mark(60, 10), lang_of);
    pc.set_order("ko", &v(&[&k]), mark(0, 5), lang_of);
    let mut phone = ReadingPlanSync::default();
    assert!(phone.merge(&pc));
    assert_eq!(
        phone.order("zh", lang_of),
        Some((v(&[&b, &a]), mark(60, 10)))
    );
    // Exporting again without a change stamps nothing.
    let same = phone.clone();
    phone.set_order("zh", &v(&[&b, &a]), mark(60, 10), lang_of);
    assert_eq!(phone, same);
    // Changed by hand on the phone: it is no longer the chosen strategy.
    phone.set_order("zh", &v(&[&c, &a, &b]), mark(0, 20), lang_of);
    assert!(pc.merge(&phone) && !pc.merge(&phone));
    assert_eq!(
        pc.order("zh", lang_of),
        Some((v(&[&c, &a, &b]), mark(0, 20)))
    );
    // Back to automatic on the desktop, while another language stays.
    pc.set_order("zh", &[], mark(0, 30), lang_of);
    assert!(phone.merge(&pc));
    assert_eq!(phone.order("zh", lang_of), Some((vec![], mark(0, 30))));
    assert_eq!(phone.order("ko", lang_of).unwrap().0, v(&[&k]));
    // A device without the books keeps their places for later.
    assert!(phone.order("zh", |_| None).is_none());
}

#[test]
fn reading_plan_excluded_by_lang_and_book_style_ratings_merge() {
    let b1 = "11".repeat(32);
    let b2 = "22".repeat(32);
    let mut local = ReadingPlanSync::default();
    local
        .excluded_by_lang
        .entry("ja".into())
        .or_default()
        .insert(
            b1.clone(),
            BookBoolMark {
                value: true,
                at: 100,
            },
        );
    let mut incoming = ReadingPlanSync::default();
    incoming
        .excluded_by_lang
        .entry("ja".into())
        .or_default()
        .insert(
            b1.clone(),
            BookBoolMark {
                value: false,
                at: 200,
            },
        );
    incoming
        .excluded_by_lang
        .entry("ko".into())
        .or_default()
        .insert(
            b2.clone(),
            BookBoolMark {
                value: true,
                at: 150,
            },
        );
    assert!(local.merge(&incoming));
    assert!(!local.excluded_by_lang["ja"][&b1].value);
    assert!(local.excluded_by_lang["ko"][&b2].value);

    let mut ratings = BookStyleRatingsSync::default();
    let mut inc_ratings = BookStyleRatingsSync::default();
    inc_ratings.books.insert(
        b1.clone(),
        BookStyleRatingSync {
            score_hundredths: 640,
            style_offset_hundredths: -120,
            updated_at: 500,
        },
    );
    assert!(ratings.merge(&inc_ratings));
    assert_eq!(ratings.books[&b1].score_hundredths, 640);
    assert_eq!(ratings.books[&b1].style_offset_hundredths, -120);
}

#[test]
fn too_much_of_one_setting_does_not_stop_the_others() {
    let rating = |at| BookStyleRatingSync {
        score_hundredths: 500,
        style_offset_hundredths: 0,
        updated_at: at,
    };
    let hex = |n: u64| format!("{n:064x}");
    let mut s = PortableSettings {
        skip_hapax: Some(true),
        form_factor: Some("watch".into()),
        book_style_ratings: Some(BookStyleRatingsSync {
            books: (0..800).map(|n| (hex(n), rating(n))).collect(),
        }),
        vocabulary: Some(VocabularyConfig {
            marked_zh: vec!["渡口".into()],
            lists: [200_000, 100_000, 10]
                .map(|n| VocabularyListSync {
                    name: n.to_string(),
                    words: vec!["词".into(); n],
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        }),
        tts_prefs: Some(TtsPrefsSync {
            langs: (0..20)
                .map(|n| (format!("l{n}"), Default::default()))
                .collect(),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert!(validate_settings(&s).is_err());
    // This version has room for all of it, older ones for less.
    let mut now = s.clone();
    assert_eq!(clean_settings(&mut now), ["tts prefs"]);
    assert_eq!(now.vocabulary.unwrap().lists.len(), 3);
    assert_eq!(now.book_style_ratings.unwrap().books.len(), 800);
    let left_out = clean_settings_for(&mut s, WordLimits::OLD);
    assert_eq!(
        left_out,
        ["the word list “200000” (too many words)", "tts prefs"]
    );
    validate_settings(&s).unwrap();
    assert_eq!((s.skip_hapax, s.form_factor), (Some(true), None));
    let vocabulary = s.vocabulary.unwrap();
    assert_eq!(vocabulary.marked_zh, ["渡口"]);
    let lists: Vec<&str> = vocabulary.lists.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(lists, ["100000", "10"]);
    let ratings = s.book_style_ratings.unwrap().books;
    // The newest.
    assert_eq!(ratings.len(), 500);
    assert!(ratings.values().all(|r| r.updated_at >= 300));

    let mut same: BTreeMap<String, u64> = (0..9).map(|n| (n.to_string(), n / 3)).collect();
    clean::keep_newest(&mut same, 4, |at| *at);
    assert_eq!(same.into_values().collect::<Vec<_>>(), [1, 2, 2, 2]);
}

#[test]
fn only_what_was_offered_can_be_picked() {
    let offer: Offer = serde_json::from_value(serde_json::json!({
        "id": id('a'), "title": "A", "filename": "a.epub", "format": "epub", "bytes": 5,
        "audio_files": [{"path": "native/0.mp3", "bytes": 5}],
    }))
    .unwrap();
    let pick = |id: String, audio: &str| Choice {
        id,
        file: true,
        place: true,
        audio_files: vec![audio.into(), audio.into()],
        ..Default::default()
    };
    let picks = vec![
        pick(id('b'), "native/0.mp3"),
        pick(id('a'), "native/0.mp3"),
        pick(id('a'), "native/0.mp3"),
    ];
    let offers = [offer];
    let kept = clean_picks(&offers, picks);
    assert_eq!(kept.len(), 1);
    assert!(kept[0].file && !kept[0].place);
    assert_eq!(kept[0].audio_files, ["native/0.mp3"]);
    select(&offers, &kept).unwrap();
}

#[test]
fn mixed_version_sync_preserves_indonesian_entries_from_older_peer() {
    // §8.3: A newer device with Indonesian (`"id"`) plans, TTS prefs, and vocabulary
    // syncing with an older device that only touches `"zh"` / `"es"` must keep its
    // `"id"` data intact without the older peer deleting it.
    let [book_zh, book_id] = ["a", "b"].map(|s| s.repeat(64));
    let lang_of = |id: &str| Some(if id == book_id { "id" } else { "zh" }.to_owned());
    let mark = |at| ReinforceMark {
        days: 30,
        floor: 85,
        at,
    };

    let mut newer_plan = ReadingPlanSync::default();
    newer_plan.set_order("zh", std::slice::from_ref(&book_zh), mark(10), lang_of);
    newer_plan.set_order("id", std::slice::from_ref(&book_id), mark(20), lang_of);

    // Older peer only knows about `"zh"` and updates `"zh"` later without ever adding `"id"`
    let mut older_plan = ReadingPlanSync::default();
    older_plan.set_order("zh", std::slice::from_ref(&book_zh), mark(30), lang_of);

    assert!(newer_plan.merge(&older_plan));
    assert_eq!(
        newer_plan.order("id", lang_of),
        Some((vec![book_id.clone()], mark(20))),
        "older peer without Indonesian must never wipe newer device's Indonesian plan"
    );

    // Settings payload with Indonesian TTS prefs & vocabulary bucket round-trips cleanly
    let mut newer_settings = PortableSettings {
        tts_prefs: Some(TtsPrefsSync {
            langs: BTreeMap::from([(
                "id".to_owned(),
                TtsLangPrefsSync {
                    azure_voice: "id-ID-GadisNeural".into(),
                    azure_rate: 5,
                    ..Default::default()
                },
            )]),
            updated_at: 200,
        }),
        vocabulary: Some(VocabularyConfig {
            langs: BTreeMap::from([(
                "id".to_owned(),
                VocabLangSync {
                    levels: vec![1, 2],
                    marked: vec!["membaca".into(), "buku".into()],
                    names: vec!["Budi".into()],
                    ..Default::default()
                },
            )]),
            lists: vec![VocabularyListSync {
                id: "list-id-1".into(),
                name: "Cerpen".into(),
                lang: Some(Lang::Id),
                words: vec!["perpustakaan".into()],
                updated_at: 200,
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    assert!(validate_settings(&newer_settings).is_ok());
    let wire = serde_json::to_string(&newer_settings).unwrap();
    let decoded: PortableSettings = serde_json::from_str(&wire).unwrap();
    assert_eq!(decoded, newer_settings);
    let left_out = clean_settings(&mut newer_settings);
    assert!(
        left_out.is_empty(),
        "valid Indonesian settings must not be dropped: {left_out:?}"
    );

    // Merging with an older peer's VocabularyConfig (no `"id"` entry) keeps `"id"` intact!
    let older_vocab = VocabularyConfig {
        marked_zh: vec!["书".into()],
        ..Default::default()
    };
    let mut merged_vocab = newer_settings.vocabulary.clone().unwrap();
    assert!(merged_vocab.merge(&older_vocab));
    assert!(merged_vocab.langs.contains_key("id"));
    assert_eq!(merged_vocab.langs["id"].marked, vec!["membaca", "buku"]);
    assert_eq!(merged_vocab.marked_zh, vec!["书"]);
}

#[test]
fn reader_presets_sync_lww_tombstones_per_book_and_ereader_roundtrip() {
    use hanstat_reading_core::presets::{
        BookPresetMark, PresetDevice, PresetLayout, PresetLayoutMode, PresetScriptFonts,
        PresetTheme, PresetTypography, ReaderPreset,
    };
    let book_id = "ab".repeat(32);
    let novel = ReaderPreset {
        id: "preset-novel".into(),
        name: "Night Novel".into(),
        device: Some(PresetDevice::Desktop),
        fonts: Some(PresetScriptFonts {
            script: "ja".into(),
            serif: Some("Shippori Mincho".into()),
            sans: None,
            kai: None,
            body_weight: Some(400),
        }),
        typography: PresetTypography {
            font_size: 20,
            line_spacing_hundredths: 180,
            ..Default::default()
        },
        layout: PresetLayout {
            mode: PresetLayoutMode::Vertical,
            ..Default::default()
        },
        theme: Some(PresetTheme {
            id: "catppuccin-mocha".into(),
            follow_app_theme: false,
        }),
        order: 0,
        updated_at: 1000,
    };

    let mut desktop = ReaderPresetsSync {
        presets: vec![novel.clone()],
        deleted: BTreeMap::new(),
        book_presets: BTreeMap::from([(
            book_id.clone(),
            BookPresetMark {
                preset_id: Some("preset-novel".into()),
                at: 1000,
            },
        )]),
    };

    // Validate & round-trip inside PortableSettings
    let mut ps = PortableSettings {
        reader_presets: Some(desktop.clone()),
        ..Default::default()
    };
    assert!(validate_settings(&ps).is_ok());
    assert!(clean_settings(&mut ps).is_empty());
    let wire = serde_json::to_string(&ps).unwrap();
    let decoded: PortableSettings = serde_json::from_str(&wire).unwrap();
    assert_eq!(decoded.reader_presets, Some(desktop.clone()));

    // E-Reader receives preset, updates font size while preserving Desktop's theme verbatim!
    let mut ereader = ReaderPresetsSync::default();
    assert!(ereader.merge(&desktop));
    assert_eq!(ereader.presets.len(), 1);
    assert_eq!(
        ereader
            .book_presets
            .get(&book_id)
            .and_then(|m| m.preset_id.as_deref()),
        Some("preset-novel")
    );
    ereader.presets[0].typography.font_size = 24;
    ereader.presets[0].typography.bold_enhancement = 14;
    ereader.presets[0].updated_at = 2000;
    // E-Reader keeps `theme` untouched on update:
    assert_eq!(
        ereader.presets[0].theme.as_ref().map(|t| t.id.as_str()),
        Some("catppuccin-mocha")
    );

    // Syncing back updates Desktop's font size, carries bold_enhancement, and retains the colour theme.
    assert!(desktop.merge(&ereader));
    assert_eq!(desktop.presets[0].typography.font_size, 24);
    assert_eq!(desktop.presets[0].typography.bold_enhancement, 14);
    assert_eq!(
        desktop.presets[0].theme.as_ref().map(|t| t.id.as_str()),
        Some("catppuccin-mocha")
    );

    // Clearing per-book assignment on E-Reader propagates LWW `None` to Desktop.
    ereader.book_presets.insert(
        book_id.clone(),
        BookPresetMark {
            preset_id: None,
            at: 2500,
        },
    );
    assert!(desktop.merge(&ereader));
    assert_eq!(
        desktop
            .book_presets
            .get(&book_id)
            .and_then(|m| m.preset_id.as_deref()),
        None
    );

    // Deletion tombstone wins over older preset, and a newer edit resurrects it.
    ereader.presets.clear();
    ereader.deleted.insert("preset-novel".into(), 3000);
    assert!(desktop.merge(&ereader));
    assert!(desktop.presets.is_empty());

    let mut resurrected = novel;
    resurrected.updated_at = 4000;
    let inc = ReaderPresetsSync {
        presets: vec![resurrected],
        ..Default::default()
    };
    assert!(desktop.merge(&inc));
    assert_eq!(desktop.presets.len(), 1);
}

#[test]
fn a_replaced_book_can_get_its_first_file_back() {
    let id = |c: char| c.to_string().repeat(64);
    let (a, b, c) = (id('a'), id('b'), id('c'));
    let mut here = LocalSyncTombstones::default();
    here.record_book_rekeyed(&a, &b, 1_000);
    assert_eq!(here.synced.resolve_rekey_target(&a), Some(b.as_str()));
    assert_eq!(
        here.replaced_books().collect::<Vec<_>>(),
        [(a.as_str(), b.as_str())]
    );
    // Another device, whose clock is behind, puts the first file back.
    let mut there = LocalSyncTombstones::default();
    there.merge_remote(&here.synced);
    there.record_book_rekeyed(&b, &a, 500);
    assert!(!there.should_delete_local_book(&a));
    here.merge_remote(&there.synced);
    // The second file stays until the first is here, though that was deleted once.
    assert!(!here.should_delete_local_book(&b));
    let mut deleted = here.clone();
    deleted.record_book_deleted_all(&a, 5_000);
    assert!(deleted.should_delete_local_book(&b));
    for d in [&here, &there] {
        assert_eq!(d.synced.resolve_rekey_target(&a), None);
        assert_eq!(d.synced.resolve_rekey_target(&b), Some(a.as_str()));
        assert!(d.replaced_books().eq([(b.as_str(), a.as_str())]));
    }
    // And a third file afterwards.
    here.record_book_rekeyed(&a, &c, 9_000);
    assert_eq!(here.synced.resolve_rekey_target(&b), Some(c.as_str()));
    assert_eq!(here.synced.resolve_rekey_target(&a), Some(c.as_str()));
    assert_eq!(here.synced.resolve_rekey_target(&c), None);
    validate_tombstones(&here.synced).unwrap();
}

#[test]
fn the_old_file_added_again_is_a_book_of_its_own() {
    let id = |c: char| c.to_string().repeat(64);
    let (a, b) = (id('a'), id('b'));
    let mut here = LocalSyncTombstones::default();
    here.record_book_rekeyed(&a, &b, 1_000);
    here.record_book_added_manual(&a, 2_000);
    assert!(here.replaced_books().all(|(old, _)| old != a));
    assert!(!here.should_delete_local_book(&a));
    // The other devices hear of it, in marks that every version accepts.
    let mut there = LocalSyncTombstones::default();
    there.record_book_rekeyed(&a, &b, 1_000);
    there.merge_remote(&here.synced);
    assert_eq!(there.synced.resolve_rekey_target(&a), None);
    validate_tombstones(&there.synced).unwrap();
    // It can be replaced again.
    there.record_book_rekeyed(&a, &b, 1_500);
    assert_eq!(there.synced.resolve_rekey_target(&a), Some(b.as_str()));
}
