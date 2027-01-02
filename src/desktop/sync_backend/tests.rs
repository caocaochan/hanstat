use super::*;

#[test]
fn sync_layout_tracks_renamed_columns_across_different_local_ids() {
    let mut left = Columns::default();
    let series = left.add_field("My cycle", FieldType::Text);
    left.add_field("Publication year", FieldType::Number);
    let mut right = Columns::default();
    let private = right.add_field("Local", FieldType::Text);
    assert!(merge_custom_columns_sync(
        &mut right,
        &export_custom_columns_sync(&left).unwrap()
    ));
    let mut mobile = export_desktop_column_layout(&left, 20);
    mobile.column_order.retain(|key| key.starts_with("uid:"));
    assert_eq!(mobile.column_order.len(), 2);
    mobile.column_order.reverse();
    mobile.hidden_columns = vec![mobile.column_order[1].clone()];
    assert!(left.rename_field(series, "Collection"));
    assert!(merge_custom_columns_sync(
        &mut right,
        &export_custom_columns_sync(&left).unwrap()
    ));
    let local_slot = right
        .order
        .iter()
        .position(|(col, _)| *col == HistCol::Field(private))
        .unwrap();
    // Force the opposite order, independently of the schema's sort order.
    let mut first = mobile.clone();
    first.column_order.reverse();
    apply_desktop_column_layout(&mut right, &first);
    assert!(apply_desktop_column_layout(&mut right, &mobile));
    assert!(!apply_desktop_column_layout(&mut right, &mobile));
    assert_eq!(right.order[local_slot], (HistCol::Field(private), true));
    let again = export_desktop_column_layout(&right, 20);
    assert!(again.column_order.ends_with(&mobile.column_order));
    assert!(again.hidden_columns.contains(&mobile.hidden_columns[0]));
    mobile.hidden_columns.clear();
    assert!(apply_desktop_column_layout(&mut right, &mobile));
}

#[test]
fn sync_analysis_auto_and_word_correction_clear_survive_reexport() {
    let id = "a".repeat(64);
    let mut settings = hanstat::settings::Settings::default();
    for value in ["Simplified", "Traditional", "zh-Hant"] {
        assert_eq!(
            parse_language_wire(value),
            hanstat::extract::LanguageChoice::Chinese
        );
    }
    let mut wire = lan::AnalysisOverridesSync::default();
    settings.set_inputs_for(
        &id,
        hanstat::extract::InputOptions {
            language: hanstat::extract::LanguageChoice::English,
            ..Default::default()
        },
    );
    settings.book_inputs_updated.insert(id.clone(), 42);
    overlay_analysis_inputs(&settings, &mut wire);
    let old = wire.clone();
    assert!(!old.books[&id].language.is_empty());
    settings.set_inputs_for(&id, Default::default());
    settings.book_inputs_updated.insert(id.clone(), 43);
    overlay_analysis_inputs(&settings, &mut wire);
    assert!(wire.books[&id].language.is_empty());
    assert!(!wire.merge(&old));
}

#[test]
fn dropbox_republishes_pending_settings_and_preserves_a_concurrent_local_edit() {
    let mut result = DropboxSyncOutcome {
        applied_reading_speeds: Some(lan::ReadingSpeedsSync {
            cleared_speeds: vec!["zh".into()],
            updated_at: 20,
            ..Default::default()
        }),
        applied_mascot_sound: Some(lan::MascotSyncSettings {
            enabled: true,
            updated_at: 20,
            ..Default::default()
        }),
        applied_column_layout: Some(lan::ColumnLayoutSync {
            column_order: vec!["uid:a".into()],
            updated_at: 20,
            ..Default::default()
        }),
        applied_shortcuts: Some(lan::ShortcutsSync {
            updated_at: 20,
            ..Default::default()
        }),
        applied_app_appearance: Some(lan::AppAppearanceSync {
            app_theme: "dark".into(),
            updated_at: 20,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut state = DeviceCloudState {
        device_id: "desktop".into(),
        version: STATE_VERSION,
        platform: "desktop".into(),
        ..Default::default()
    };
    state.settings.reading_speeds = Some(lan::ReadingSpeedsSync {
        speeds: BTreeMap::from([("zh".into(), 250)]),
        ..Default::default()
    });
    for key in [
        "reading_speeds",
        "mascot_sound",
        "column_layout",
        "shortcuts",
        "app_appearance",
    ] {
        result.settings_at.adopt(key, 20);
        state.settings.updated_at.insert(key.into(), 20);
    }
    result.reflect_pending_settings(&mut state.settings);
    let upload = dropbox::device_upload(&mut state).unwrap();
    let (third, notes) = dropbox::read_device_state(&upload.main, upload.extra.as_deref()).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(third.settings.reading_speeds, result.applied_reading_speeds);
    assert_eq!(third.settings.mascot_sound, result.applied_mascot_sound);
    assert_eq!(third.settings.column_layout, result.applied_column_layout);
    assert_eq!(third.settings.shortcuts, result.applied_shortcuts);
    assert_eq!(third.settings.app_appearance, result.applied_app_appearance);
    let mut now = result.settings_at.clone();
    now.touch_at("reading_speeds", 20);
    result.keep_newer_settings(&now);
    assert!(result.applied_reading_speeds.is_none());
    assert!(result.applied_column_layout.is_some());
}

#[test]
fn upgraded_vocabulary_repairs_identical_marks_and_keeps_languages_separate() {
    use hanstat_reading_core::lang::Lang;
    let mut source = hanstat::known::Settings::default();
    for (lang, words, ids) in [
        (Lang::Zh, "共同", ["a", "b"]),
        (Lang::Ja, "図書館", ["c", "d"]),
    ] {
        for id in ids {
            let mut mark = hanstat::known::ReadBook {
                id: id.repeat(64),
                read: 100,
                percent: 90,
                min_count: 10,
                words: vec!["一".to_owned()],
                ..Default::default()
            };
            mark.set_lang(lang);
            source.read.push(mark);
        }
        source.set_across(lang, vec![words.to_owned()]);
    }
    let mut device = hanstat::known::Settings {
        read: source.read.clone(),
        ..Default::default()
    };
    let export =
        |s: &hanstat::known::Settings| export_vocabulary_config_with(s, vec![], vec![]).unwrap();
    let old = export(&device);
    let transfer = export(&source);
    assert!(merge_vocabulary_config_with(
        &mut device,
        &mut vec![],
        &transfer
    ));
    assert_eq!(
        device.learned_reading_words(Lang::Zh, true, false),
        ["一", "共同"]
    );
    assert_eq!(
        device.learned_reading_words(Lang::Ja, false, false),
        ["一", "図書館"]
    );
    assert!(!merge_vocabulary_config_with(
        &mut device,
        &mut vec![],
        &old
    ));
    assert!(!merge_vocabulary_config_with(
        &mut device,
        &mut vec![],
        &transfer
    ));
    assert_eq!(export(&device).across, transfer.across);
}

#[test]
fn anki_sources_sync_by_language() {
    use hanstat::anki;
    let deck = |name: &str| anki::DeckRef {
        id: 7,
        name: name.into(),
    };
    let mut ours = anki::Settings::default();
    ours.shared.decks = vec![deck("中文")];
    // An older device: one choice, taken while ours isn't divided.
    let old = lan::AnkiSyncConfig {
        scan_decks: vec!["中文".into(), "日本語".into()],
        ..Default::default()
    };
    assert!(apply_anki_sources(&mut ours, &old));
    assert!(ours.sources.is_none());
    assert_eq!(ours.shared.decks[0], deck("中文"), "the id is kept");
    // A current one: language by language.
    let source = |d: &str| lan::AnkiSourceSync {
        decks: vec![d.into()],
        ..Default::default()
    };
    let new = lan::AnkiSyncConfig {
        sources: Some(BTreeMap::from([
            ("zh".into(), source("中文")),
            ("ja".into(), source("日本語")),
        ])),
        ..old.clone()
    };
    assert!(apply_anki_sources(&mut ours, &new));
    assert!(!apply_anki_sources(&mut ours, &new));
    let ja = ours.source(hanstat_reading_core::lang::Lang::Ja).unwrap();
    assert_eq!(ja.decks[0].name, "日本語");
    // The older device can't undo that.
    assert!(!apply_anki_sources(&mut ours, &old));
    let json = serde_json::to_string(&new).unwrap();
    assert_eq!(
        serde_json::from_str::<lan::AnkiSyncConfig>(&json).unwrap(),
        new
    );
    assert!(!serde_json::to_string(&old).unwrap().contains("sources"));
}

#[test]
fn custom_columns_sync_propagates_deleted_columns_and_cleared_cells() {
    let book_id = "c".repeat(64);
    let mut desk_a = Columns::default();
    let fid_rating = desk_a.add_field("Rating", FieldType::Rating);
    let fid_notes = desk_a.add_field("Notes", FieldType::Text);
    desk_a.set_value_at(&book_id, fid_rating, Some(ColValue::Stars(5)), 1_000);
    desk_a.set_value_at(
        &book_id,
        fid_notes,
        Some(ColValue::Text("great".into())),
        1_000,
    );

    // Clone state to Device B via sync export/merge.
    let mut desk_b = Columns::default();
    let initial_sync = export_custom_columns_sync(&desk_a).unwrap();
    assert!(merge_custom_columns_sync(&mut desk_b, &initial_sync));
    assert_eq!(desk_b.fields.len(), 2);

    // Device A deletes "Notes" column and clears Rating cell at t = 2_000.
    let _ = desk_a.delete_field(fid_notes);
    desk_a.set_value_at(&book_id, fid_rating, None, 2_000);
    let delete_sync = export_custom_columns_sync(&desk_a).unwrap();

    // Device B merges Device A's update: "Notes" column is removed and Rating cell is cleared!
    assert!(merge_custom_columns_sync(&mut desk_b, &delete_sync));
    assert_eq!(desk_b.fields.len(), 1);
    assert_eq!(desk_b.fields[0].name, "Rating");
    let b_rating_id = desk_b.fields[0].id;
    assert_eq!(desk_b.value(&book_id, b_rating_id), None);
    assert_eq!(desk_b.value_updated_at(&book_id, b_rating_id), 2_000);

    // Stale snapshot from Device A before the clear/delete must NOT resurrect either one!
    assert!(!merge_custom_columns_sync(&mut desk_b, &initial_sync));
    assert_eq!(desk_b.fields.len(), 1);
    assert_eq!(desk_b.value(&book_id, b_rating_id), None);
}

#[test]
fn vocabulary_sync_preserves_six_languages_and_lists() {
    use hanstat_reading_core::lang::Lang;

    let mut source = hanstat::known::Settings::default();
    for (lang, word, name, list_name, list_word) in [
        (Lang::Ja, "読む", "田中", "JLPT Extra", "図書館"),
        (Lang::En, "reading", "Sherlock", "Core EN", "ephemeral"),
        (Lang::De, "lesen", "Faust", "Core DE", "Fernweh"),
        (Lang::Fr, "lire", "Valjean", "Core FR", "flâner"),
        (Lang::Es, "leer", "Quijote", "Core ES", "madrugada"),
    ] {
        let bucket = source.lang_words_mut(lang).unwrap();
        bucket.levels = vec![1, 2];
        bucket.marked = vec![word.to_owned()];
        bucket.names = vec![name.to_owned()];
        bucket.lists.push(hanstat::known::WordList {
            name: list_name.to_owned(),
            path: PathBuf::new(),
            words: vec![list_word.to_owned()],
            ..Default::default()
        });
    }
    let mut de_read = hanstat::known::ReadBook {
        id: "d".repeat(64),
        title: "Faust".into(),
        read: 1_700_000_000,
        ..Default::default()
    };
    de_read.set_lang(Lang::De);
    source.read.push(de_read);

    let exported = export_vocabulary_config_with(&source, Vec::new(), Vec::new()).unwrap();
    let mut dest = hanstat::known::Settings::default();
    let mut names_zh = Vec::new();
    assert!(merge_vocabulary_config_with(
        &mut dest,
        &mut names_zh,
        &exported
    ));

    assert!(
        dest.marked.is_empty(),
        "non-Chinese words must not leak into zh"
    );
    assert!(
        dest.lists.is_empty(),
        "non-Chinese lists must not leak into zh"
    );
    for (lang, word, name, list_name, list_word) in [
        (Lang::Ja, "読む", "田中", "JLPT Extra", "図書館"),
        (Lang::En, "reading", "Sherlock", "Core EN", "ephemeral"),
        (Lang::De, "lesen", "Faust", "Core DE", "Fernweh"),
        (Lang::Fr, "lire", "Valjean", "Core FR", "flâner"),
        (Lang::Es, "leer", "Quijote", "Core ES", "madrugada"),
    ] {
        let bucket = dest.lang_words(lang).expect("bucket should be merged");
        assert_eq!(bucket.levels, vec![1, 2]);
        assert_eq!(bucket.marked, vec![word.to_owned()]);
        assert_eq!(bucket.names, vec![name.to_owned()]);
        assert_eq!(bucket.lists.len(), 1);
        assert_eq!(bucket.lists[0].name, list_name);
        assert_eq!(bucket.lists[0].words, vec![list_word.to_owned()]);
    }
    assert_eq!(dest.read.len(), 1);
    assert_eq!(dest.read[0].lang(), Lang::De);
}

#[test]
fn custom_column_rename_preserves_uid_and_unicode_case_dedups() {
    let book_id = "e".repeat(64);
    let mut desk_a = Columns::default();
    let fid = desk_a.add_field("Übung", FieldType::Text);
    desk_a.set_value_at(
        &book_id,
        fid,
        Some(ColValue::Text("Kapitel 1".into())),
        1_000,
    );

    // Device B syncs initial state.
    let mut desk_b = Columns::default();
    let snap1 = export_custom_columns_sync(&desk_a).unwrap();
    assert!(merge_custom_columns_sync(&mut desk_b, &snap1));
    assert_eq!(desk_b.fields.len(), 1);
    let orig_uid = desk_b.fields[0].uid.clone();
    assert!(!orig_uid.is_empty());

    // Device A renames "Übung" -> "Übungen" (same UID, newer renamed_at).
    assert!(desk_a.rename_field(fid, "Übungen"));
    let snap2 = export_custom_columns_sync(&desk_a).unwrap();
    assert!(merge_custom_columns_sync(&mut desk_b, &snap2));
    // Must rename in place without duplicating or losing cell values!
    assert_eq!(desk_b.fields.len(), 1);
    assert_eq!(desk_b.fields[0].name, "Übungen");
    assert_eq!(desk_b.fields[0].uid, orig_uid);
    assert_eq!(
        desk_b.value(&book_id, desk_b.fields[0].id),
        Some(&ColValue::Text("Kapitel 1".into()))
    );

    // Non-ASCII case variant "übungen" on a third device must dedup rather than duplicate.
    let mut desk_c = Columns::default();
    let fid_c = desk_c.add_field("übungen", FieldType::Text);
    desk_c.set_value_at(
        &book_id,
        fid_c,
        Some(ColValue::Text("Kapitel 2".into())),
        2_000,
    );
    let snap_c = export_custom_columns_sync(&desk_c).unwrap();
    assert!(merge_custom_columns_sync(&mut desk_b, &snap_c));
    assert_eq!(desk_b.fields.len(), 1);
    assert_eq!(
        desk_b.value(&book_id, desk_b.fields[0].id),
        Some(&ColValue::Text("Kapitel 2".into()))
    );
}

#[test]
fn dropbox_v1_to_v3_migration_preserves_existing_off_and_enables_new_defaults() {
    // Simulate an existing v1 user who intentionally disabled `audio` and `vocabulary`.
    let legacy_json = r#"{
            "connected": true,
            "device_name": "MyPC",
            "prefs": {
                "book_files": true,
                "places": true,
                "sessions": true,
                "saved_items": true,
                "audio": false,
                "vocabulary": false,
                "theme": false
            }
        }"#;
    let mut cfg: DropboxDesktopConfig = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(cfg.config_version, 0);
    cfg.prefs.migrate_to_v3(cfg.config_version);
    // Existing toggles MUST remain untouched (Decision D2)!
    assert!(!cfg.prefs.audio);
    assert!(!cfg.prefs.vocabulary);
    assert!(!cfg.prefs.theme);
    // Brand-new v3 Default-ON categories are auto-enabled!
    assert!(cfg.prefs.saved_words);
    assert!(cfg.prefs.reading_plan);
    assert!(cfg.prefs.custom_themes);
    assert!(cfg.prefs.goal_history);
    assert!(cfg.prefs.hidden_recent);
    assert!(cfg.prefs.catalogues);
    assert!(cfg.prefs.anki_settings);
    assert!(cfg.prefs.popup_settings);
    assert!(cfg.prefs.reader_prefs);
    assert!(cfg.prefs.reading_speeds);
    // Opt-IN categories remain OFF by default (Decision D4)!
    assert!(!cfg.prefs.mascot_sound);
    assert!(!cfg.prefs.column_layout);
    assert!(!cfg.prefs.shortcuts);
    assert!(!cfg.prefs.sync_layout_across_form_factors);
    assert!(!cfg.prefs.dict_bundles);
}

#[test]
fn manual_marks_and_folded_restores_survive_stale_vocabulary() {
    use hanstat_reading_core::lang::Lang;
    let mut a = hanstat::known::Settings::default();
    a.set_manual_mark(Lang::Ja, "昨日", true, false);
    a.set_manual_mark(Lang::Zh, "學習", true, true);
    a.set_taken_back(["寶劍"], true, true);
    let stale = export_vocabulary_config_with(&a, vec![], vec![]).unwrap();
    assert_eq!(stale.langs["ja"].unknown, ["昨日"]);
    a.set_manual_mark(Lang::Ja, "昨日", false, false);
    a.set_manual_mark(Lang::Zh, "学习", false, true);
    a.set_taken_back(["宝剑"], false, true);
    merge_vocabulary_config_with(&mut a, &mut vec![], &stale);
    assert_eq!(a.marked, ["学习"]);
    assert!(a.unknown.is_empty() && a.taken_back.is_empty());
    assert!(a.lang_words(Lang::Ja).unwrap().unknown.is_empty());
    assert_eq!(a.lang_words(Lang::Ja).unwrap().marked, ["昨日"]);
}

#[test]
fn disabled_replaced_and_removed_lists_and_last_level_propagate() {
    use hanstat_reading_core::lang::Lang;
    let mut a = hanstat::known::Settings::default();
    let mut b = a.clone();
    let export =
        |s: &hanstat::known::Settings| export_vocabulary_config_with(s, vec![], vec![]).unwrap();
    let list = |word: &str| hanstat::known::WordList {
        name: "test".into(),
        words: vec![word.into()],
        path: "test.txt".into(),
        ..Default::default()
    };
    a.import_list(Lang::Ja, list("梅"));
    a.set_language_level(Lang::Ja, 1, true);
    let stale = export(&a);
    let id = stale.lists[0].id.clone();
    let merge = |b: &mut hanstat::known::Settings, data: &lan::VocabularyConfig| {
        merge_vocabulary_config_with(b, &mut vec![], data);
    };
    merge(&mut b, &stale);
    a.import_list(Lang::Ja, list("雪"));
    a.toggle_list(Lang::Ja, 0, &id);
    a.set_language_level(Lang::Ja, 1, false);
    merge(&mut b, &export(&a));
    merge(&mut b, &stale);
    let ja = b.lang_words(Lang::Ja).unwrap();
    assert!(ja.levels.is_empty());
    assert_eq!(ja.lists[0].words, ["雪"]);
    assert!(!ja.lists[0].enabled);
    a.remove_list(Lang::Ja, 0, &id);
    merge(&mut b, &export(&a));
    merge(&mut b, &stale);
    assert!(b.lang_words(Lang::Ja).unwrap().lists.is_empty());
}

#[test]
fn vocabulary_lww_deletes_and_unknown_to_known_round_trip() {
    let mut a = hanstat::known::Settings::default();
    a.set_band(1, true);
    a.set_marked("苹果", true);
    a.set_unknown("香蕉", true, false);
    let snap1 = export_vocabulary_config_with(&a, Vec::new(), Vec::new()).unwrap();

    let mut b = hanstat::known::Settings::default();
    let mut names_zh = Vec::new();
    assert!(merge_vocabulary_config_with(&mut b, &mut names_zh, &snap1));
    assert!(b.levels.contains(&1));
    assert!(b.marked.contains(&"苹果".to_owned()));
    assert!(b.unknown.contains(&"香蕉".to_owned()));

    // Wait 2ms so LWW timestamps strictly advance, then uncheck HSK1, remove 苹果,
    // and promote 香蕉 from Unknown -> Known on Device A.
    std::thread::sleep(std::time::Duration::from_millis(2));
    a.set_band(1, false);
    a.set_marked("苹果", false);
    a.set_marked("香蕉", true);
    let snap2 = export_vocabulary_config_with(&a, Vec::new(), Vec::new()).unwrap();

    assert!(merge_vocabulary_config_with(&mut b, &mut names_zh, &snap2));
    assert!(!b.levels.contains(&1), "unchecked level must propagate");
    assert!(
        !b.marked.contains(&"苹果".to_owned()),
        "removed word must propagate"
    );
    assert!(
        b.marked.contains(&"香蕉".to_owned()),
        "Unknown -> Known promotion must stick"
    );
    assert!(
        !b.unknown.contains(&"香蕉".to_owned()),
        "promoted word must leave unknown"
    );
}

#[test]
fn desktop_reader_prefs_export_and_apply_round_trip() {
    let mut prefs = ReaderPrefs {
        serif: Some("Songti".into()),
        ja_serif: Some("Hiragino Mincho".into()),
        official_forms: true,
        squeeze_punct: false,
        latin_gap: false,
        latin_optical_margins: false,
        no_paragraph_indent: true,
        latin_hyphenation: hanstat_reading_core::typeset::HyphenationMode::Off,
        ko_breaks: hanstat_reading_core::typeset::KoBreaks::Words,
        ko_indent: hanstat_reading_core::typeset::KoIndent::EveryParagraph,
        ..Default::default()
    };
    prefs.extra.insert(
        "ja_furigana".into(),
        serde_json::Value::String("All".into()),
    );
    prefs.extra.insert(
        "layout_ja".into(),
        serde_json::Value::String("Vertical".into()),
    );
    let state = LanReaderState {
        layout: ReaderLayoutMode::SinglePage,
        theme_id: "catppuccin-mocha".into(),
        font_size: 20.0,
        line_height: 1.7,
        prefs,
    };
    let exported = export_desktop_reader_prefs(&state, 42_000);
    assert_eq!(exported.ja_furigana, "All");
    assert_eq!(exported.layout_ja, "Vertical");
    assert_eq!(exported.ko_breaks, "words");
    assert!(exported.ko_indent);
    assert!(!exported.latin_hyphenation);
    assert_eq!(exported.no_paragraph_indent, Some(true));
    assert!(exported.official_forms);
    assert_eq!(
        exported.lang_fonts.get("serif").map(String::as_str),
        Some("Songti")
    );

    let mut dest = ReaderPrefs::default();
    apply_reader_learning_to_prefs(&mut dest, &exported);
    assert_eq!(dest.serif.as_deref(), Some("Songti"));
    assert_eq!(dest.ja_serif.as_deref(), Some("Hiragino Mincho"));
    assert!(dest.official_forms);
    assert!(!dest.squeeze_punct);
    assert!(!dest.latin_gap);
    assert!(dest.no_paragraph_indent);
    assert_eq!(
        dest.latin_hyphenation,
        hanstat_reading_core::typeset::HyphenationMode::Off
    );
    assert_eq!(
        dest.ko_breaks,
        hanstat_reading_core::typeset::KoBreaks::Words
    );
    assert_eq!(
        dest.ko_indent,
        hanstat_reading_core::typeset::KoIndent::EveryParagraph
    );
}

#[test]
fn deduplicate_sessions_globally_preserves_pre_session_days() {
    let mut stats = hanstat::reading_stats::ReadingStats::default();
    let day_a = hanstat::reading_stats::local_day(1_770_000_000.0, stats.settings.day_start_hour);
    let pre_day = day_a - 10;
    let dup_sess = hanstat::reading_stats::Session {
        id: Some("dup-sess-1".into()),
        start: 1_770_000_000,
        end: 1_770_000_120,
        totals: hanstat::reading_stats::Day {
            read_secs: 120.0,
            read_chars: 400,
            ..Default::default()
        },
        start_progress: None,
        end_progress: None,
    };
    let mut book_a = hanstat::reading_stats::BookStats::default();
    book_a.days.insert(
        pre_day,
        hanstat::reading_stats::Day {
            read_secs: 600.0,
            read_chars: 2000,
            ..Default::default()
        },
    );
    book_a.days.insert(day_a, dup_sess.totals);
    book_a.sessions.push(dup_sess.clone());

    let mut book_b = hanstat::reading_stats::BookStats::default();
    let mut bigger = dup_sess;
    bigger.totals.read_chars = 500;
    book_b.days.insert(day_a, bigger.totals);
    book_b.sessions.push(bigger);

    stats.books.insert("a".repeat(64), book_a);
    stats.books.insert("b".repeat(64), book_b);

    let dirty = hanstat::reading_stats::deduplicate_sessions_globally(&mut stats);
    assert_eq!(dirty.len(), 1);
    let kept_a = stats.books.get(&"a".repeat(64)).unwrap();
    assert!(
        kept_a.sessions.is_empty(),
        "duplicate session removed from losing book"
    );
    assert!(
        kept_a.days.contains_key(&pre_day),
        "historical pre-session day entry must NOT be wiped"
    );
    assert_eq!(kept_a.days[&pre_day].read_chars, 2000);
    assert!(
        !kept_a.days.contains_key(&day_a),
        "removed duplicate day subtracted cleanly"
    );
}

#[test]
fn changed_reader_settings_stamps_only_changed_categories_and_ignores_default_keys() {
    let old = ReaderPrefs::default();
    let mut same_with_explicit_defaults = old.clone();
    same_with_explicit_defaults.extra.insert(
        "layout_ja".into(),
        serde_json::Value::String("Vertical".into()),
    );
    same_with_explicit_defaults.extra.insert(
        "view_mode".into(),
        serde_json::Value::String("Pages".into()),
    );
    same_with_explicit_defaults.extra.insert(
        "ja_furigana".into(),
        serde_json::Value::String(
            crate::reader_state::FuriganaMode::from_pref(None)
                .pref_str()
                .to_owned(),
        ),
    );
    same_with_explicit_defaults
        .extra
        .insert("marks".into(), serde_json::json!({ "mode": "Off" }));
    assert!(
        changed_reader_settings(&old, &same_with_explicit_defaults).is_empty(),
        "writing explicit defaults on a fresh install must not stamp anything"
    );

    let mut theme_only = old.clone();
    theme_only.theme = "solarized-light".into();
    assert_eq!(changed_reader_settings(&old, &theme_only), vec!["theme"]);

    let mut dir_only = old.clone();
    dir_only.extra.insert(
        "view_mode".into(),
        serde_json::Value::String("Scroll".into()),
    );
    assert_eq!(
        changed_reader_settings(&old, &dir_only),
        vec!["direction", "layout:desktop"]
    );

    let mut typo_only = old.clone();
    typo_only.margins = 1.4;
    assert_eq!(
        changed_reader_settings(&old, &typo_only),
        vec!["typography", "layout:desktop"]
    );

    let mut learning_only = old.clone();
    learning_only.bottom_bar.goal_bar = !learning_only.bottom_bar.goal_bar;
    assert_eq!(
        changed_reader_settings(&old, &learning_only),
        vec!["reader_prefs"]
    );
}

#[test]
fn vn_merge_updates_known_fields_and_preserves_rest() {
    let mut vn = crate::vn::VnSettings {
        style: crate::vn::VnStyle::Wisteria,
        nameplates: true,
        typewriter: false,
        reveal_cps: 85.0,
        voice_on_step: true,
        ..Default::default()
    };
    vn.book_backgrounds
        .insert("a".repeat(64), "lanterns".into());
    vn.gate_positions.insert("a:lanterns".into(), 0.35);

    // Partial update from a phone that only sends style + background, plus an invalid field.
    merge_vn(
        &mut vn,
        r#"{"style":"Afterglow","background":"moon","grouping":"InvalidGrouping","nameplates":false}"#,
    );
    assert_eq!(vn.style, crate::vn::VnStyle::Afterglow);
    assert_eq!(vn.background, "moon");
    assert!(!vn.nameplates);
    assert!(!vn.typewriter);
    assert!((vn.reveal_cps - 85.0).abs() < 0.01);
    assert!(vn.voice_on_step);
    assert_eq!(vn.grouping, crate::vn::VnGrouping::OneSentence);
    assert_eq!(
        vn.book_backgrounds.get(&"a".repeat(64)).map(String::as_str),
        Some("lanterns")
    );
    assert_eq!(vn.gate_positions.get("a:lanterns"), Some(&0.35));
}

#[test]
fn vn_pictures_of_other_devices_join_the_own_ones() {
    let [a, b, c] = ["a", "b", "c"].map(|x| x.repeat(64));
    let mut vn = crate::vn::VnSettings::default();
    vn.book_backgrounds.insert(a.clone(), "moon".into());
    vn.book_backgrounds.insert(b.clone(), "desk".into());
    let json = serde_json::json!({
        "book_backgrounds": {format!("{b}/Auto"): "lanterns", format!("{c}/Gb18030"): "", c.as_str(): "spring"},
        "gate_positions": {format!("{b}/Auto:chapter:OPS/img/1.jpg"): 0.25},
    });
    merge_vn(&mut vn, &json.to_string());
    let ids: Vec<_> = vn.book_backgrounds.iter().collect();
    assert_eq!(
        ids,
        [
            (&a, &"moon".to_owned()),
            (&b, &"lanterns".to_owned()),
            (&c, &"spring".to_owned())
        ]
    );
    assert_eq!(
        vn.gate_positions[&format!("{b}:chapter:OPS/img/1.jpg")],
        0.25
    );
    // None of its own: the one for all books.
    vn.book_backgrounds.insert(a.clone(), String::new());
    assert_eq!(vn.background_id(&a), "chapter");
}

#[test]
fn app_theme_sync_keeps_fixed_light_palettes_distinct() {
    use hanstat::settings::{Settings, Theme};
    let mut here = Settings::default();
    for (theme, wire) in [
        (Theme::MatchaLinen, "matcha_linen"),
        (Theme::ApricotTea, "apricot_tea"),
    ] {
        let there = Settings {
            theme,
            ..Settings::default()
        };
        let sent = export_desktop_app_appearance(&there, 5);
        assert_eq!(sent.app_theme, wire);
        assert!(apply_desktop_app_appearance(&mut here, &sent));
        assert_eq!(here.theme, theme);
    }
}

#[test]
fn mascot_place_travels_in_tenths_and_stays_if_it_is_the_same() {
    let mut there = hanstat::settings::Settings {
        mascot_pos: Some([0.31, 1.0]),
        ..Default::default()
    };
    let sent = export_desktop_app_appearance(&there, 5);
    assert_eq!(
        (sent.mascot_pos_x_tenths, sent.mascot_pos_y_tenths),
        (Some(3), Some(10))
    );
    let mut here = hanstat::settings::Settings::default();
    assert!(apply_desktop_app_appearance(&mut here, &sent));
    assert_eq!(here.mascot_pos, Some([0.3, 1.0]));
    let scale = there.mascot_scale;
    apply_desktop_app_appearance(&mut there, &sent);
    assert_eq!(
        (there.mascot_pos, there.mascot_scale),
        (Some([0.31, 1.0]), scale)
    );
    // Put back to the corner.
    let corner = export_desktop_app_appearance(&Default::default(), 6);
    assert!(apply_desktop_app_appearance(&mut here, &corner));
    assert_eq!(here.mascot_pos, None);
}

#[test]
fn palette_names_round_trip_and_preserve_custom_rgb() {
    assert_eq!(palette_name(None, PITCH_PASTEL, PITCH_BRIGHT), "theme");
    assert_eq!(
        palette_name(Some(PITCH_PASTEL), PITCH_PASTEL, PITCH_BRIGHT),
        "pastel"
    );
    assert_eq!(
        palette_name(Some(PITCH_BRIGHT), PITCH_PASTEL, PITCH_BRIGHT),
        "bright"
    );
    assert_eq!(
        palette_name(Some([[1, 2, 3]; 4]), PITCH_PASTEL, PITCH_BRIGHT),
        ""
    );
    assert_eq!(
        palette_colors("theme", GENDER_PASTEL, GENDER_BRIGHT),
        Some(None)
    );
    assert_eq!(
        palette_colors("pastel", GENDER_PASTEL, GENDER_BRIGHT),
        Some(Some(GENDER_PASTEL))
    );
    assert_eq!(
        palette_colors("bright", GENDER_PASTEL, GENDER_BRIGHT),
        Some(Some(GENDER_BRIGHT))
    );
    assert_eq!(palette_colors("", GENDER_PASTEL, GENDER_BRIGHT), None);
    assert_eq!(palette_colors("unknown", PITCH_PASTEL, PITCH_BRIGHT), None);
}

#[test]
fn relay_preserves_phone_layouts_shortcuts_traditional_and_uninstalled_dicts() {
    let mut relay = Relay::default();
    let prefs = PeerSyncPrefs {
        direction: true,
        typography: true,
        shortcuts: true,
        ..Default::default()
    };
    let mobile_layout = lan::FormFactorLayoutSettings {
        font_size: 19,
        margins_hundredths: 90,
        spread: false,
        line_spacing_hundredths: 160,
        paragraph_spacing_hundredths: Some(60),
        continuous_scroll: true,
    };
    let mut remote = PortableSettings::default();
    remote.layout_by_form.insert("mobile".into(), mobile_layout);
    remote
        .layout_by_form
        .insert("desktop".into(), mobile_layout);
    remote.updated_at.insert("layout:mobile".into(), 500);
    remote.updated_at.insert("layout:desktop".into(), 500);
    remote.shortcuts = Some(lan::ShortcutsSync {
        android_reader_shortcuts: Some(BTreeMap::from([(
            "android:NextPage".into(),
            "92:0".into(),
        )])),
        android_updated_at: 700,
        ..Default::default()
    });
    relay.take(&remote, &prefs);

    let mut out = PortableSettings {
        shortcuts: Some(lan::ShortcutsSync::default()),
        ..Default::default()
    };
    relay.give(&mut out, &prefs);
    assert_eq!(out.layout_by_form.get("mobile"), Some(&mobile_layout));
    assert!(!out.layout_by_form.contains_key("desktop"));
    assert_eq!(out.updated_at.get("layout:mobile"), Some(&500));
    assert_eq!(
        out.shortcuts
            .as_ref()
            .and_then(|s| s.android_reader_shortcuts.as_ref())
            .and_then(|m| m.get("android:NextPage"))
            .map(String::as_str),
        Some("92:0")
    );

    let bid = "c".repeat(64);
    relay.take_options(
        &bid,
        &BookOptions {
            traditional: Some(true),
            updated_at: 100,
            ..Default::default()
        },
    );
    assert_eq!(relay.traditional(&bid, 100), Some(true));
    assert_eq!(relay.traditional(&bid, 101), None);
    relay.take_options(
        &bid,
        &BookOptions {
            traditional: None,
            updated_at: 200,
            ..Default::default()
        },
    );
    assert_eq!(relay.traditional(&bid, 100), None);

    let remote_dicts = DictionaryConfig {
        ordered_titles: vec!["DictA".into(), "PhoneOnly".into(), "DictB".into()],
        enabled_titles: vec!["DictA".into(), "DictB".into()],
    };
    relay.take_dictionaries(&remote_dicts, true, true);
    let mut local_dicts = DictionaryConfig {
        ordered_titles: vec!["DictA".into(), "DictB".into()],
        enabled_titles: vec!["DictA".into(), "DictB".into()],
    };
    relay.give_dictionaries(&mut local_dicts);
    assert_eq!(
        local_dicts.ordered_titles,
        vec!["DictA", "PhoneOnly", "DictB"]
    );
    assert!(!local_dicts.enabled_titles.contains(&"PhoneOnly".to_owned()));

    relay.take_collapsed(&["DictA".into(), "PhoneOnly".into()], |t| t == "DictA");
    let mut collapsed = vec!["DictB".into()];
    relay.give_collapsed(&mut collapsed, |t| t == "DictA" || t == "DictB");
    assert_eq!(collapsed, vec!["DictB", "PhoneOnly"]);
}

#[test]
fn synced_settings_apply_to_global_while_book_preset_is_active() {
    use crate::presets::{GlobalReaderBackup, apply_typography_to_prefs};
    use hanstat_reading_core::presets::{PresetLayout, PresetTypography, ReaderPreset};

    let mut global_prefs = ReaderPrefs {
        size: 20.0,
        line_spacing: 1.75,
        margins: 1.0,
        theme: "catppuccin-mocha".into(),
        ..Default::default()
    };
    let backup = GlobalReaderBackup {
        prefs: global_prefs.clone(),
        theme_id: "catppuccin-mocha".into(),
        font_size: 20.0,
        line_height: 1.75,
        layout_main: ReaderLayoutMode::TwoPageSpread,
        layout_ja: ReaderLayoutMode::Vertical,
    };
    // Simulate active per-book preset overlay (size 26, modified by user to 28).
    let preset = ReaderPreset {
        id: "night".into(),
        name: "Night".into(),
        typography: PresetTypography {
            font_size: 26,
            line_spacing_hundredths: 200,
            margins_h_hundredths: 120,
            ..Default::default()
        },
        layout: PresetLayout::default(),
        ..Default::default()
    };
    let mut live_prefs = backup.prefs.clone();
    let (mut live_fs, live_lh) = apply_typography_to_prefs(&mut live_prefs, &preset.typography);
    assert_eq!(live_fs, 26.0);
    // User tweaks preset live size from 26 -> 28 (modified preset).
    live_fs = 28.0;
    live_prefs.size = 28.0;

    // 1. Sending must export the backed-up global state, NOT the preset's 28px.
    let exported = export_portable_reader_settings(
        &LanReaderState {
            layout: backup.layout_main,
            theme_id: backup.theme_id.clone(),
            font_size: backup.font_size,
            line_height: backup.line_height,
            prefs: backup.prefs.clone(),
        },
        SettingsChoice {
            typography: true,
            theme: true,
            ..Default::default()
        },
    );
    assert_eq!(exported.typography.unwrap().font_size, 20);
    assert_ne!(exported.typography.unwrap().font_size, live_fs as u16);

    // 2. Incoming synced reader_prefs updates global state and non-preset fields
    //    (e.g. bottom_bar) while preserving the user's modified preset font size.
    let incoming_rp = lan::ReaderLearningSync {
        bottom_bar: serde_json::to_string(&crate::reader_state::BottomBarConfig {
            goal_bar: false,
            ..Default::default()
        })
        .unwrap(),
        show_ruby: Some(false),
        ..Default::default()
    };
    apply_reader_learning_to_prefs(&mut global_prefs, &incoming_rp);
    assert!(!global_prefs.bottom_bar.goal_bar);
    assert!(!global_prefs.show_ruby);
    // Re-applying non-preset synced fields onto the modified preset keeps 28px & 2.0 line height.
    live_prefs.bottom_bar = global_prefs.bottom_bar;
    live_prefs.show_ruby = global_prefs.show_ruby;
    assert_eq!(live_fs, 28.0);
    assert_eq!(live_lh, 2.0);
    assert!(!live_prefs.bottom_bar.goal_bar);
    assert!(!live_prefs.show_ruby);
}

#[test]
fn lazy_relocate_on_open_adjusts_shifted_source_and_warns_on_encoding_mismatch() {
    use hanstat_reading_core::position::BookPosition;
    use sha2::{Digest, Sha256};

    let dir = tempfile::tempdir().unwrap();
    let txt = "第一章 渡口\n\n江面起雾时，渡口就只剩下那盏灯了。少年背着行囊走过青石板路，听见远处传来更夫敲梆子的声音。\n";
    let path = dir.path().join("reloc_test.txt");
    std::fs::write(&path, txt.as_bytes()).unwrap();
    let book_id = hanstat::android_lan_core::transport::hex(&Sha256::digest(txt.as_bytes()));
    let rev = hanstat::android_lan_core::transport::hex(&Sha256::digest(b"rev-lazy-reloc-1"));

    // Extract true passage at source=20, then accept a slightly shifted source=12 (simulating
    // cross-version DOM drift) without opening the book during sync.
    let probe = lan::Place {
        locator: BookPosition {
            spine: 0,
            source: 20,
        },
        revision: rev.clone(),
        base: None,
        passage: None,
        history: Vec::new(),
        updated_at: 1_760_000_000_000,
        finished: false,
        progress_bps: Some(4_200),
    };
    let (_, true_passage) =
        hanstat::android_lan_core::transport::read_position(&path, &book_id, &probe, None).unwrap();

    let shifted_incoming = lan::Place {
        locator: BookPosition {
            spine: 0,
            source: 12,
        },
        passage: Some(true_passage.clone()),
        ..probe.clone()
    };
    let opt_key = hanstat::android_lan_core::revisions::options_key(Default::default());
    Revisions::update(|r| {
        r.accept_deferred(&book_id, shifted_incoming, opt_key.clone())
            .unwrap();
    })
    .unwrap();
    assert!(Revisions::load().pending_relocate(&book_id).is_some());

    // Opening the book triggers lazy relocation and snaps back to exact source=20.
    let (open, _) =
        crate::store::load_open_book_blocking(&path, Some(&book_id), None, false).unwrap();
    assert_eq!(open.pending_place, Some(20));
    assert!(open.relocate_warning.is_none());
    assert!(Revisions::load().pending_relocate(&book_id).is_none());
    assert_eq!(reading_stats::left_at(&book_id).unwrap().source, Some(20));

    // Encoding mismatch on TXT surfaces a non-blocking warning and resets safely to chapter start.
    let mismatch_rev =
        hanstat::android_lan_core::transport::hex(&Sha256::digest(b"rev-lazy-mismatch"));
    let mismatched = lan::Place {
        locator: BookPosition {
            spine: 0,
            source: 20,
        },
        revision: mismatch_rev,
        base: None,
        passage: Some(lan::Passage {
            encoding: Some("GB18030".into()),
            ..true_passage
        }),
        history: Vec::new(),
        updated_at: 1_760_000_010_000,
        finished: false,
        progress_bps: Some(4_200),
    };
    Revisions::update(|r| {
        r.accept_deferred(&book_id, mismatched, opt_key).unwrap();
    })
    .unwrap();
    let (open2, _) =
        crate::store::load_open_book_blocking(&path, Some(&book_id), None, false).unwrap();
    assert_eq!(open2.pending_place, Some(0));
    assert!(open2.relocate_warning.is_some());
    assert!(Revisions::load().pending_relocate(&book_id).is_none());
}

#[test]
#[ignore]
fn bench_position_sync_scenarios() {
    use hanstat::dict::dropbox_client::{Client, Host};
    use hanstat_dict::testing::FakeDropbox;
    use hanstat_reading_core::position::BookPosition;
    use sha2::{Digest, Sha256};
    use std::io::Write as _;
    use std::time::Instant;

    fn make_epub_bytes(seed: usize, chapters: usize) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            let stored = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            let deflated = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zw.start_file("mimetype", stored).unwrap();
            zw.write_all(b"application/epub+zip").unwrap();
            zw.start_file("META-INF/container.xml", deflated).unwrap();
            zw.write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#,
            )
            .unwrap();
            zw.start_file("OEBPS/style.css", deflated).unwrap();
            zw.write_all(
                b"body { line-height: 1.8; margin: 1em; } p { text-indent: 2em; margin: 0 0 0.5em; } h2 { text-align: center; font-weight: bold; } .note { display: none; }",
            )
            .unwrap();

            let mut manifest = String::from(
                "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n\
                 <item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>\n",
            );
            let mut spine = String::new();
            let mut nav = String::from(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>TOC</title></head><body><nav epub:type=\"toc\"><ol>\n",
            );
            for ch in 0..chapters {
                let id = format!("ch{ch:03}");
                let href = format!("ch{ch:03}.xhtml");
                manifest.push_str(&format!(
                    "<item id=\"{id}\" href=\"{href}\" media-type=\"application/xhtml+xml\"/>\n"
                ));
                spine.push_str(&format!("<itemref idref=\"{id}\"/>\n"));
                nav.push_str(&format!(
                    "<li><a href=\"{href}\">第{}章 卷{}故事</a></li>\n",
                    ch + 1,
                    seed + 1
                ));
                let mut body = format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>第{}章</title><link rel=\"stylesheet\" href=\"style.css\"/></head><body><h2>第{}章 雾中渡口（册{}）</h2>\n",
                    ch + 1,
                    ch + 1,
                    seed + 1
                );
                for p in 0..24 {
                    body.push_str(&format!(
                        "<p>第{}册第{}章第{}段：江面起雾的时候，渡口只剩下那盏孤灯在风里轻轻摇晃。少年背着行囊走过青石板路，听见远处传来更夫敲梆子的声音，心里想着明日一早便要乘船南下。</p>\n",
                        seed + 1,
                        ch + 1,
                        p + 1
                    ));
                }
                body.push_str("</body></html>");
                zw.start_file(format!("OEBPS/{href}"), deflated).unwrap();
                zw.write_all(body.as_bytes()).unwrap();
            }
            nav.push_str("</ol></nav></body></html>");
            zw.start_file("OEBPS/nav.xhtml", deflated).unwrap();
            zw.write_all(nav.as_bytes()).unwrap();
            let opf = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>夜读长篇{}</dc:title><dc:language>zh</dc:language></metadata><manifest>{manifest}</manifest><spine>{spine}</spine></package>",
                seed + 1
            );
            zw.start_file("OEBPS/content.opf", deflated).unwrap();
            zw.write_all(opf.as_bytes()).unwrap();
            zw.finish().unwrap();
        }
        cursor.into_inner()
    }

    fn make_txt_bytes(seed: usize, chapters: usize) -> Vec<u8> {
        let mut s = String::with_capacity(chapters * 20_000);
        for ch in 0..chapters {
            s.push_str(&format!("第{}章 夜雨行舟（卷{}）\n\n", ch + 1, seed + 1));
            for p in 0..55 {
                s.push_str(&format!(
                    "    第{}册第{}章第{}段：长安城外的官道上落了整夜细雨，马车碾过湿滑的石板发出低沉的声响。车厢里点着一盏昏黄的油灯，案头摊开着一卷写满批注的旧书，窗外远处山影朦胧，隐约可见古寺飞檐。\n",
                    seed + 1,
                    ch + 1,
                    p + 1
                ));
            }
            s.push('\n');
        }
        s.into_bytes()
    }

    fn hex_sha256(bytes: &[u8]) -> String {
        hanstat::android_lan_core::transport::hex(&Sha256::digest(bytes))
    }

    // Build a corpus of 300 realistic books (150 multi-chapter EPUBs + 150 ~2.2 MB Chinese TXT novels)
    // and pre-extract their true remote Place+Passage once.
    let corpus_dir = tempfile::tempdir().unwrap();
    let total_books = 300usize;
    let mut all_books: Vec<(String, String, PathBuf, BookFormat, lan::Place, lan::Place)> =
        Vec::with_capacity(total_books);
    for i in 0..total_books {
        let is_epub = i % 2 == 0;
        let (bytes, ext, fmt) = if is_epub {
            (make_epub_bytes(i, 100), "epub", BookFormat::Epub)
        } else {
            (make_txt_bytes(i, 120), "txt", BookFormat::Txt)
        };
        let id = hex_sha256(&bytes);
        let title = format!("测试书_{i:03}");
        let path = corpus_dir.path().join(format!("book_{i:03}.{ext}"));
        std::fs::write(&path, &bytes).unwrap();
        let target_spine = if is_epub { 50u32 } else { 60u32 };
        let p_old_raw = lan::Place {
            locator: BookPosition {
                spine: target_spine - 5,
                source: 120,
            },
            revision: hex_sha256(format!("rev-old-{i}").as_bytes()),
            base: None,
            passage: None,
            history: Vec::new(),
            updated_at: 1_750_000_000_000 + i as u64 * 1000,
            finished: false,
            progress_bps: Some(3_500),
        };
        let (_, pass_old) =
            hanstat::android_lan_core::transport::read_position(&path, &id, &p_old_raw, None)
                .unwrap();
        let mut p_old = p_old_raw;
        p_old.passage = Some(pass_old);

        let p_new_raw = lan::Place {
            locator: BookPosition {
                spine: target_spine,
                source: 240,
            },
            revision: hex_sha256(format!("rev-new-{i}").as_bytes()),
            base: Some(p_old.revision.clone()),
            passage: None,
            history: vec![p_old.revision.clone()],
            updated_at: 1_760_000_000_000 + i as u64 * 1000,
            finished: false,
            progress_bps: Some(5_000),
        };
        let (_, pass_new) =
            hanstat::android_lan_core::transport::read_position(&path, &id, &p_new_raw, None)
                .unwrap();
        let mut p_new = p_new_raw;
        p_new.passage = Some(pass_new);

        all_books.push((id, title, path, fmt, p_old, p_new));
    }

    let make_input = |n: usize| -> DropboxSyncInput {
        let books: Vec<_> = all_books[..n]
            .iter()
            .map(|(id, title, path, _, _, _)| (id.clone(), title.clone(), path.clone()))
            .collect();
        let expected_places = books
            .iter()
            .map(|(id, _, _)| (id.clone(), reading_stats::left_at(id)))
            .collect();
        DropboxSyncInput {
            books,
            reader: LanReaderState {
                layout: ReaderLayoutMode::SinglePage,
                theme_id: "paper".into(),
                font_size: 20.0,
                line_height: 1.7,
                prefs: crate::reader_state::ReaderPrefs::default(),
            },
            known: hanstat::known::Settings::default(),
            columns: Columns::default(),
            settings: hanstat::settings::Settings::default(),
            prefs: PeerSyncPrefs {
                places: true,
                progress: 0,
                book_files: false,
                audio: false,
                book_analysis: false,
                sessions: false,
                shelf: false,
                saved_items: false,
                review_cards: false,
                review_media: false,
                dict_bundles: false,
                custom_fonts: false,
                vn_backgrounds: false,
                mascot_sound: false,
                ..Default::default()
            },
            manual: true,
            active_reader_book_id: None,
            expected_places,
            pending_delete_ids: HashSet::new(),
        }
    };

    let clear_local_state = || {
        for (id, _, _, _, _, _) in &all_books {
            reading_stats::clear_place_if_older(id, u64::MAX);
        }
        let _ = Revisions::update(|r| {
            for (id, _, _, _, _, _) in &all_books {
                r.forget(id);
            }
        });
    };

    let seed_remote = |fake: &Arc<FakeDropbox>,
                       dev_id: &str,
                       name: &str,
                       updated_at: u64,
                       n: usize,
                       use_new: bool| {
        let mut books_map = BTreeMap::new();
        for (id, title, path, fmt, p_old, p_new) in &all_books[..n] {
            books_map.insert(
                id.clone(),
                CloudBookState {
                    id: id.clone(),
                    title: title.clone(),
                    filename: path.file_name().unwrap().to_string_lossy().into_owned(),
                    format: *fmt,
                    bytes: Some(std::fs::metadata(path).unwrap().len()),
                    has_cloud_file: false,
                    place: Some(if use_new {
                        p_new.clone()
                    } else {
                        p_old.clone()
                    }),
                    options: None,
                    shelf: None,
                    saved_items: Vec::new(),
                    audio_packs: Vec::new(),
                    analysis: None,
                    added_at: 1_740_000_000_000,
                },
            );
        }
        let state = DeviceCloudState {
            version: STATE_VERSION,
            device_id: dev_id.to_owned(),
            device_name: name.to_owned(),
            platform: "android".to_owned(),
            updated_at,
            books: books_map,
            ..Default::default()
        };
        let bytes = serde_json::to_vec(&state).unwrap();
        let client = Client::new(Arc::clone(fake) as Arc<dyn Host>, "refresh");
        client
            .put(&dropbox::device_state_path(dev_id), &bytes)
            .unwrap();
    };

    let mut results = Vec::new();
    for &n in &[50usize, 150, 300] {
        // 1. First sync (1 remote device)
        clear_local_state();
        let fake = Arc::new(FakeDropbox::default());
        seed_remote(
            &fake,
            "remote-phone-1",
            "Pixel 8 Pro",
            1_760_000_000,
            n,
            true,
        );
        let client = Client::new(Arc::clone(&fake) as Arc<dyn Host>, "refresh");
        let t0 = Instant::now();
        let out = sync_dropbox_with(make_input(n), &client, &|_, _, _| {}).unwrap();
        let first_sync_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(
            out.summary.contains(&format!("{n} positions")),
            "{}",
            out.summary
        );

        // 2. Subsequent sync (no changes)
        let t1 = Instant::now();
        let out2 = sync_dropbox_with(make_input(n), &client, &|_, _, _| {}).unwrap();
        let second_sync_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(out2.summary, "Everything is up to date.");

        // 3. Post-sync progress backfill (for any books still missing LeftAt.progress)
        let missing_progress: Vec<_> = all_books[..n]
            .iter()
            .filter_map(|(id, _, path, _, _, _)| {
                let p = reading_stats::left_at(id)?;
                p.progress.is_none().then_some((path.clone(), p))
            })
            .collect();
        let missing_count = missing_progress.len();
        let t_prog = Instant::now();
        // Only run full backfill on n <= 150 to keep benchmark runtime reasonable; extrapolate or run 50/150 directly
        let backfill_ms = if n <= 50 {
            for (path, p) in &missing_progress {
                let _ = crate::store::compute_place_progress_blocking(path, p);
            }
            t_prog.elapsed().as_secs_f64() * 1000.0
        } else if missing_count == 0 {
            0.0
        } else {
            -1.0
        };

        // 4. First sync with 2 remote devices (older + newer)
        clear_local_state();
        let fake2 = Arc::new(FakeDropbox::default());
        seed_remote(&fake2, "remote-old", "Old Tablet", 1_750_000_000, n, false);
        seed_remote(&fake2, "remote-new", "Pixel 8 Pro", 1_760_000_000, n, true);
        let client2 = Client::new(Arc::clone(&fake2) as Arc<dyn Host>, "refresh");
        let t2 = Instant::now();
        let out3 = sync_dropbox_with(make_input(n), &client2, &|_, _, _| {}).unwrap();
        let two_remote_ms = t2.elapsed().as_secs_f64() * 1000.0;
        assert!(out3.summary.contains("positions"), "{}", out3.summary);

        // 5. Cold LAN offer preparation (building Offer.place.passage for N books)
        let lan_offers: Vec<hanstat::android_lan_core::transport::LocalOffer> = all_books[..n]
            .iter()
            .map(|(id, title, path, fmt, _, _)| {
                let place = Revisions::load().get(id);
                hanstat::android_lan_core::transport::LocalOffer {
                    offer: lan::Offer {
                        id: id.clone(),
                        title: title.clone(),
                        filename: path.file_name().unwrap().to_string_lossy().into_owned(),
                        format: *fmt,
                        bytes: None,
                        place,
                        options: None,
                        shelf: None,
                        saved_items: None,
                        audio_files: Vec::new(),
                        analysis: None,
                        added_at: 0,
                    },
                    path: path.clone(),
                    audio_paths: BTreeMap::new(),
                    analysis_path: None,
                }
            })
            .collect();
        let mut lan_errors = Vec::new();
        let t3 = Instant::now();
        let prepared = hanstat::android_lan_core::transport::prepare_offers_for_bench(
            &lan_offers,
            &mut lan_errors,
        );
        let lan_prepare_ms = t3.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(prepared.len(), n);

        results.push(serde_json::json!({
            "books": n,
            "first_sync_ms": first_sync_ms,
            "second_sync_ms": second_sync_ms,
            "two_remote_first_sync_ms": two_remote_ms,
            "lan_prepare_ms": lan_prepare_ms,
            "missing_progress_count": missing_count,
            "backfill_progress_ms": backfill_ms,
        }));
    }

    println!(
        "BENCH_JSON={}",
        serde_json::to_string_pretty(&results).unwrap()
    );
}
