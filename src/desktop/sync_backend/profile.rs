//! Backups: the whole profile.

use super::*;

pub fn backup_snapshot(
    store: &YeduStore,
    reader: &LanReaderState,
) -> Result<hanstat_sync::backup::Profile, String> {
    let prefs = PeerSyncPrefs {
        column_layout: true,
        shortcuts: true,
        app_appearance: true,
        mascot_sound: true,
        ..Default::default()
    };
    let input = build_lan_snapshot(LanSnapshotInput::of(store, reader), prefs, lan_wire::WIRE)?;
    Ok(hanstat_sync::backup::Profile {
        settings: input.settings,
        books: input.offers.into_iter().map(|b| b.offer).collect(),
        sessions: input.sessions,
        tombstones: input.tombstones,
    })
}

/// Backup imports deliberately go through the same conflict/tombstone merge as LAN sync.
pub fn merge_backup(
    store: &mut YeduStore,
    profile: hanstat_sync::backup::Profile,
    files: Vec<hanstat::books::Imported>,
) -> Result<LanPollOutcome, String> {
    let prefs = PeerSyncPrefs {
        column_layout: true,
        shortcuts: true,
        app_appearance: true,
        mascot_sound: true,
        ..Default::default()
    };
    let offers = profile.books;
    let positions = offers
        .iter()
        .filter_map(|b| {
            b.place
                .as_ref()
                .map(|p| (b.id.clone(), p.locator.source as usize))
        })
        .collect();
    let options = offers
        .iter()
        .filter_map(|b| b.options.map(|v| (b.id.clone(), v)))
        .collect();
    let shelf = offers
        .iter()
        .filter_map(|b| b.shelf.clone().map(|v| (b.id.clone(), v)))
        .collect();
    let saved_items = offers
        .iter()
        .filter_map(|b| b.saved_items.clone().map(|v| (b.id.clone(), v)))
        .collect();
    let plan = TransferPlan {
        upload_settings: prefs.settings_choice(),
        upload_sessions: true,
        upload: offers
            .iter()
            .map(|b| Choice {
                id: b.id.clone(),
                file: b.bytes.is_some(),
                place: b.place.is_some(),
                options: b.options.is_some(),
                shelf: b.shelf.is_some(),
                saved_items: b.saved_items.is_some(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let applied = AppliedTransfer {
        plan,
        files,
        phone: Receipt::default(),
        errors: Vec::new(),
        positions,
        options,
        shelf,
        saved_items,
        settings: profile.settings,
        sessions: profile.sessions,
        tombstones: profile.tombstones,
        audio_files_stored: 0,
        analyses: BTreeMap::new(),
        assets_stored: Vec::new(),
        review_items: 0,
        review_media: 0,
    };
    let mut out = LanPollOutcome::default();
    let expected = offers
        .iter()
        .map(|b| (b.id.clone(), reading_stats::left_at(&b.id)))
        .collect();
    let receipt = apply_lan_transfer(
        store,
        applied,
        &PeerSyncPrefs::default(),
        ("a backup", &[]),
        &offers,
        &expected,
        &mut out,
    );
    if !receipt.errors.is_empty() {
        return Err(receipt.errors.join("\n"));
    }
    out.changed = true;
    Ok(out)
}

/// Clear local portable profile state prior to a verified `Replace local profile`
/// restore (never touching credentials, OAuth tokens, or API keys).
pub fn reset_portable_profile_for_replace(
    store: &mut YeduStore,
    keep_book_ids: &std::collections::HashSet<String>,
) -> Result<(), String> {
    // First, since it stops here if the statistics cannot be copied aside.
    reading_stats::reset_for_replace()?;
    let books_dir = hanstat::books::dir_in(&hanstat::history::History::path());
    let existing_ids: Vec<String> = store.books.iter().map(|b| b.id.clone()).collect();
    for id in existing_ids {
        if !keep_book_ids.contains(&id) {
            let _ = store.history.remove(&id);
            let dir = books_dir.join(&id);
            if dir.is_dir() {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    store.books.retain(|b| keep_book_ids.contains(&b.id));
    store.books_rev = store.books_rev.wrapping_add(1);

    // Kept books go back to what their files say, before the backup is read.
    hanstat::covers::store().replace(Default::default())?;
    let settings = &mut store.settings;
    settings.book_authors.clear();
    settings.book_series.clear();
    settings.book_titles_updated.clear();
    for (id, title) in std::mem::take(&mut settings.book_file_titles) {
        if let Some(mut entry) = store.history.find(&id).cloned() {
            entry.title = title;
            store.history.record(entry, false)?;
        }
    }
    store.settings.save()?;

    crate::saved_words::clear_all()?;
    let saved_items_dir = hanstat::models::app_dir().join("saved-items");
    if saved_items_dir.is_dir() {
        let _ = std::fs::remove_dir_all(&saved_items_dir);
    }
    let _ = crate::theme::save_custom_themes(&[]);
    let _ = crate::presets::ReaderPresetsStore::clear_all();
    store.known = hanstat::known::Settings::default();
    let _ = store.known.save();
    store.plan_settings = hanstat::plan::Settings::default();
    store.left_out.clear();
    let _ = store.plan_settings.save();
    store.columns = hanstat::library_columns::Columns::default();
    store.columns_rev = store.columns_rev.wrapping_add(1);
    let _ = store.columns.save();
    let _ = LocalSyncTombstones::default().save();
    let revs_path = hanstat::models::app_dir().join("android-sync-places.json");
    if revs_path.is_file() {
        let _ = std::fs::remove_file(&revs_path);
    }
    Ok(())
}
