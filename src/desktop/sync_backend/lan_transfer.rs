//! LAN sync: what is sent, planned and applied.

use super::*;

/// A LAN sync that is running.
pub struct SyncActivity {
    pub peer_id: String,
    pub name: String,
    pub live: Live,
}

impl SyncActivity {
    pub(super) fn new(peer_id: &str, name: &str) -> Self {
        Self {
            peer_id: peer_id.to_owned(),
            name: name.to_owned(),
            live: Live::default(),
        }
    }

    pub fn text(&self) -> String {
        self.live.text(&self.name)
    }
}

/// A sync broke off: add the books that had arrived, and use the files.
pub(super) fn keep_partial(
    store: &mut YeduStore,
    books: Vec<hanstat::books::Imported>,
    assets: &[lan::AssetOffer],
    out: &mut LanPollOutcome,
) {
    let _ = LocalSyncTombstones::update(|marks| {
        for b in &books {
            marks.record_book_synced_import(&b.id, 0);
        }
        hanstat::dict::sync_files::note_received(marks, assets);
    });
    out.need_dict_reload |= assets.iter().any(|a| a.kind == "dict_bundle");
    out.need_fonts_reload |= assets.iter().any(|a| a.kind == "font");
    out.import_paths.extend(
        books
            .into_iter()
            .filter(|b| store.history.find(&b.id).is_none())
            .map(|b| b.path),
    );
}

/// What a LAN sync needs from the app's memory. Copied on the window's thread;
/// everything on disk is read later, on another.
pub(super) struct LanSnapshotInput {
    pub(super) books: Vec<ShelfRow>,
    pub(super) langs: Vec<(String, hanstat_reading_core::lang::Lang)>,
    pub(super) settings: hanstat::settings::Settings,
    pub(super) known: hanstat::known::Settings,
    pub(super) columns: Columns,
    pub(super) reader: LanReaderState,
}

impl LanSnapshotInput {
    pub(super) fn of(store: &YeduStore, reader: &LanReaderState) -> Self {
        Self {
            books: shelf_rows(store),
            langs: book_langs(&store.history),
            settings: store.settings.clone(),
            known: store.known.clone(),
            columns: store.columns.clone(),
            reader: reader.clone(),
        }
    }
}

pub(super) fn book_langs(
    history: &hanstat::history::History,
) -> Vec<(String, hanstat_reading_core::lang::Lang)> {
    history
        .all()
        .map(|e| (e.id.clone(), e.stats.language.lang()))
        .collect()
}

pub(super) fn prepare_snapshot(
    input: LanSnapshotInput,
    prefs: PeerSyncPrefs,
    wire: u32,
    reply: mpsc::Sender<Result<SessionInput, String>>,
) {
    std::thread::spawn(move || {
        if wire >= lan_wire::WIRE {
            sync_files::folders().remove_packed();
        }
        let _ = reply.send(build_lan_snapshot(input, prefs, wire));
    });
}

pub(super) struct ShelfBook {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) format: BookFormat,
    pub(super) path: PathBuf,
}

/// A book as the Library has it in memory.
pub(super) struct ShelfRow {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) path: PathBuf,
}

/// Books that a sync brought and that are still being analysed. The Library
/// doesn't have them yet, but the next sync must not fetch them again.
pub(super) static ARRIVING: Mutex<BTreeMap<String, PathBuf>> = Mutex::new(BTreeMap::new());

pub(super) fn note_arriving(id: &str, path: &std::path::Path) {
    ARRIVING
        .lock()
        .unwrap()
        .insert(id.to_owned(), path.to_owned());
}

/// Their ids, titles and files.
pub fn arriving_books(in_library: impl Fn(&str) -> bool) -> Vec<(String, String, PathBuf)> {
    let mut all = ARRIVING.lock().unwrap();
    all.retain(|id, path| !in_library(id) && path.is_file());
    all.iter()
        .map(|(id, path)| {
            let title = path.file_stem().unwrap_or_default().to_string_lossy();
            (id.clone(), title.into_owned(), path.clone())
        })
        .collect()
}

pub(super) fn shelf_rows(store: &YeduStore) -> Vec<ShelfRow> {
    let arriving = arriving_books(|id| store.history.find(id).is_some());
    store
        .history
        .all()
        .map(|b| (b.id.clone(), b.title.clone(), b.path.clone()))
        .chain(arriving)
        .map(|(id, title, path)| ShelfRow { id, title, path })
        .collect()
}

pub(super) fn collect_shelf(books: Vec<ShelfRow>) -> Vec<ShelfBook> {
    let hist_path = hanstat::history::History::path();
    let books_dir = hanstat::books::dir_in(&hist_path);
    books
        .into_iter()
        .filter_map(|book| {
            let path =
                hanstat::books::stored(&books_dir, &book.id).unwrap_or_else(|| book.path.clone());
            let format = match path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("epub") => BookFormat::Epub,
                Some("txt" | "text") => BookFormat::Txt,
                _ => return None,
            };
            if !lan::is_book_id(&book.id) {
                return None;
            }
            Some(ShelfBook {
                id: book.id.clone(),
                title: book.title.clone(),
                format,
                path,
            })
        })
        .collect()
}

pub(super) fn export_portable_reader_settings(
    reader: &LanReaderState,
    choice: SettingsChoice,
) -> PortableSettings {
    let mut ps = PortableSettings {
        form_factor: Some("desktop".to_owned()),
        ..Default::default()
    };
    if choice.direction {
        ps.direction = Some(DirectionSettings {
            vertical: reader.layout == ReaderLayoutMode::Vertical,
            spread: reader.layout == ReaderLayoutMode::TwoPageSpread,
            continuous_scroll: reader.layout == ReaderLayoutMode::ContinuousScroll,
        });
    }
    if choice.typography {
        ps.typography = Some(TypographySettings {
            sans_default: reader.prefs.sans_default,
            font_size: lan::clamp_text_size(reader.font_size.round()) as u16,
            line_spacing_hundredths: (reader.line_height * 100.0).round().clamp(110.0, 260.0)
                as u16,
            paragraph_spacing_hundredths: reader
                .prefs
                .paragraph_spacing
                .map(|p| (p * 100.0).round().clamp(0.0, 300.0) as u16),
            margins_hundredths: (reader.prefs.margins * 100.0).round().clamp(40.0, 200.0) as u16,
        });
    }
    if choice.direction || choice.typography {
        ps.layout_by_form.insert(
            "desktop".to_owned(),
            lan::FormFactorLayoutSettings {
                font_size: lan::clamp_text_size(reader.font_size.round()) as u16,
                margins_hundredths: (reader.prefs.margins * 100.0).round().clamp(40.0, 200.0)
                    as u16,
                spread: reader.layout == ReaderLayoutMode::TwoPageSpread,
                line_spacing_hundredths: (reader.line_height * 100.0).round().clamp(110.0, 260.0)
                    as u16,
                paragraph_spacing_hundredths: reader
                    .prefs
                    .paragraph_spacing
                    .map(|p| (p * 100.0).round().clamp(0.0, 300.0) as u16),
                continuous_scroll: reader.layout == ReaderLayoutMode::ContinuousScroll,
            },
        );
    }
    if choice.theme {
        let custom_themes = crate::theme::load_custom_themes();
        let rth = crate::theme::resolve_reader_theme(&reader.theme_id, &custom_themes);
        ps.theme = Some(ThemeSettings {
            id: rth.id.to_owned(),
            dark: rth.dark,
            paper: format!("#{:06x}", rth.page),
            ink: format!("#{:06x}", rth.ink),
        });
    }
    ps
}

pub(super) fn resolve_desktop_place(
    revisions: &mut Revisions,
    id: &str,
    path: &std::path::Path,
) -> Option<lan::Place> {
    if let Some(place) = revisions.get(id) {
        return Some(place);
    }
    find_place_source(id, path)?;
    revisions.get(id)
}

/// Give an older position its place in the source text, which needs the book.
pub(super) fn find_place_source(id: &str, path: &std::path::Path) -> Option<()> {
    let local = reading_stats::left_at(id)?;
    if local.source.is_some() {
        return None;
    }
    let input = hanstat::settings::Settings::load().inputs_for(path, Some(id));
    let epub = hanstat_reading_core::epub::Epub::open_bounded(path, input.encoding, input.language)
        .ok()?;
    let spine_path = epub.spine.get(local.spine as usize)?;
    let source = if local.offset == 0 {
        0u32
    } else {
        let ch = hanstat_reading_core::tree::build(
            &epub,
            spine_path,
            &mut hanstat_reading_core::tree::SheetCache::default(),
        );
        ch.source_for_counted_offset(local.offset as usize)
    };
    if reading_stats::update_place_source(id, local.spine, local.offset, source) {
        let _ = reading_stats::save();
    }
    Some(())
}

pub(super) fn build_lan_snapshot(
    input: LanSnapshotInput,
    prefs: PeerSyncPrefs,
    wire: u32,
) -> Result<SessionInput, String> {
    let store = input;
    let reader = &store.reader;
    let new = wire >= lan_wire::WIRE;
    let _ = reading_stats::deduplicate_sessions_once();
    let mut shelf = collect_shelf(store.books);
    // The last opened first: an old phone takes only so many.
    shelf.sort_by_cached_key(|b| std::cmp::Reverse(reading_stats::left_at(&b.id).map(|p| p.saved)));
    let tombstones = LocalSyncTombstones::load();
    let mut places = BTreeMap::new();
    if prefs.places {
        // Books are opened before the revisions are locked: the reader needs them.
        for b in &shelf {
            find_place_source(&b.id, &b.path);
        }
        places = Revisions::update(|revs| {
            shelf
                .iter()
                .filter_map(|b| Some((b.id.clone(), revs.get(&b.id)?)))
                .collect::<BTreeMap<_, _>>()
        })?;
    }
    let script_marks = crate::script_view::SavedState::load();
    let covers = hanstat::covers::store().marks();
    let relay = Relay::load();
    let mut notes = Vec::new();
    let mut local = Vec::new();
    for book in &shelf {
        let bytes = if prefs.book_files {
            book.path
                .metadata()
                .ok()
                .map(|m| m.len())
                .filter(|&size| size > 0 && size <= book.format.max_bytes())
        } else {
            None
        };
        let place = places.remove(&book.id);
        let shelf_meta = if prefs.shelf {
            let ser = store.settings.book_series.get(&book.id);
            let author = store.settings.book_authors.get(&book.id);
            Some(ShelfMeta {
                title: Some(book.title.chars().take(250).collect()),
                series: ser.and_then(|s| s.series.clone()),
                series_index_tenths: ser.and_then(|s| s.series_index_tenths),
                read: Some(store.known.read_book(&book.id).is_some()),
                script: script_marks.mark(&book.id),
                title_at: store
                    .settings
                    .book_titles_updated
                    .get(&book.id)
                    .copied()
                    .unwrap_or(0),
                series_at: ser.map_or(0, |s| s.updated_at),
                series_cleared: ser.is_some_and(|s| s.series.is_none() && s.updated_at > 0),
                author: author.map(|a| a.author.clone()),
                author_at: author.map_or(0, |a| a.updated_at),
                cover: covers.get(&book.id).cloned(),
            })
        } else {
            None
        };
        let saved_items = prefs
            .saved_items
            .then(|| lan_saved::load_book(&book.id))
            .filter(|items| !items.is_empty());
        let opt_ts = store
            .settings
            .book_inputs_updated
            .get(&book.id)
            .copied()
            .unwrap_or(0);
        let options = if prefs.shelf {
            let inp = store
                .settings
                .book_inputs
                .get(&book.id)
                .copied()
                .unwrap_or_default();
            if inp != hanstat::extract::InputOptions::default() || opt_ts > 0 {
                Some(BookOptions {
                    encoding: inp.encoding,
                    language: inp.language,
                    traditional: relay.traditional(&book.id, opt_ts),
                    updated_at: opt_ts,
                })
            } else {
                None
            }
        } else {
            None
        };
        let (audio_files, audio_paths) = if prefs.audio {
            let collected = crate::tts_engine::collect_book_audio_files(&book.id, &book.path);
            let mut offers_vec = Vec::new();
            let mut paths_map = BTreeMap::new();
            for (rel, path) in collected {
                if offers_vec.len() >= lan::MAX_AUDIO_FILES_PER_BOOK {
                    break;
                }
                if let Ok(meta) = path.metadata()
                    && meta.len() > 0
                    && meta.len() <= lan::MAX_AUDIO_FILE_BYTES
                {
                    offers_vec.push(AudioFileOffer {
                        path: rel.clone(),
                        bytes: meta.len(),
                    });
                    paths_map.insert(rel, path);
                }
            }
            (offers_vec, paths_map)
        } else {
            (Vec::new(), BTreeMap::new())
        };
        let (analysis_meta, analysis_path) = if prefs.book_analysis {
            let meta = hanstat_sync::analysis::read_analysis_meta(&synced_analysis_path(&book.id));
            let ap = meta.as_ref().map(|_| synced_analysis_path(&book.id));
            (meta, ap)
        } else {
            (None, None)
        };
        if bytes.is_none()
            && place.is_none()
            && options.is_none()
            && shelf_meta.is_none()
            && saved_items.is_none()
            && audio_files.is_empty()
            && analysis_meta.is_none()
        {
            continue;
        }
        let filename = book
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Book")
            .chars()
            .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':'))
            .take(60)
            .collect();
        local.push(LocalOffer {
            offer: Offer {
                id: book.id.clone(),
                title: book.title.chars().take(250).collect(),
                filename,
                format: book.format,
                bytes,
                place,
                options,
                shelf: shelf_meta,
                saved_items,
                audio_files,
                analysis: analysis_meta,
                added_at: tombstones.added_at(&book.id),
            },
            path: book.path.clone(),
            audio_paths,
            analysis_path,
        });
    }

    let ts = SettingsSyncTimestamps::load();
    let mut offered_settings = export_portable_reader_settings(
        reader,
        SettingsChoice {
            direction: prefs.direction,
            typography: prefs.typography,
            theme: prefs.theme,
            ..Default::default()
        },
    );
    if prefs.dict_order || prefs.dict_enabled {
        offered_settings.dictionaries = export_dictionary_config();
    }
    if prefs.vocabulary {
        offered_settings.vocabulary = export_vocabulary_config(&store.known);
    }
    if prefs.tracker {
        offered_settings.tracker = Some(reading_stats::export_tracker_sync_settings());
    }
    if prefs.custom_columns {
        offered_settings.custom_columns = export_custom_columns_sync(&store.columns);
    }
    if prefs.skip_hapax {
        offered_settings.skip_hapax = Some(store.settings.skip_hapax);
    }
    if prefs.studied_languages
        && (!store.settings.studied_languages.is_empty() || ts.get("studied_languages") > 0)
    {
        offered_settings.studied_languages = Some(store.settings.studied_language_tags());
    }
    if prefs.lastingtales {
        offered_settings.lastingtales =
            export_lastingtales_sync(&store.settings, ts.get("lastingtales"));
    }
    if prefs.saved_words {
        match crate::saved_words::export_sync() {
            Ok(sw) => offered_settings.saved_words = sw.any().then_some(sw),
            Err(e) => notes.push(format!(
                "The saved words of the computer were not sent: {e}"
            )),
        }
    }
    if prefs.comics {
        match hanstat::comics::sync_out() {
            Ok(comics) => offered_settings.comics = comics,
            Err(e) => notes.push(format!("The comics of the computer were not sent: {e}")),
        }
    }
    if prefs.goal_history {
        let gh = reading_stats::export_goal_history_sync();
        if gh.any() {
            offered_settings.goal_history = Some(gh);
        }
    }
    if prefs.hidden_recent {
        let hr = reading_stats::export_hidden_recent_sync();
        if hr.any() {
            offered_settings.hidden_recent = Some(hr);
        }
    }
    if prefs.custom_themes {
        let ct = export_desktop_custom_themes();
        if ct.any() {
            offered_settings.custom_themes = Some(ct);
        }
    }
    if prefs.reader_presets {
        let rp = export_desktop_reader_presets();
        if rp.any() {
            offered_settings.reader_presets = Some(rp);
        }
    }
    if prefs.reading_plan {
        let book_langs: BTreeMap<String, String> = store
            .langs
            .iter()
            .map(|(id, lang)| (id.clone(), lang.tag().to_owned()))
            .collect();
        let rp = export_desktop_reading_plan(&book_langs);
        if rp.any() {
            offered_settings.reading_plan = Some(rp);
        }
    }
    if prefs.catalogues {
        let local_books_map: BTreeMap<String, (String, PathBuf)> = shelf
            .iter()
            .map(|b| (b.id.clone(), (b.title.clone(), b.path.clone())))
            .collect();
        let cats = load_desktop_catalogue_registry(&local_books_map);
        if cats.any() {
            offered_settings.catalogues = Some(cats);
        }
    }
    if prefs.reading_speeds {
        offered_settings.reading_speeds = Some(export_desktop_reading_speeds(
            &store.settings,
            ts.get("reading_speeds"),
        ));
    }
    if prefs.analysis_overrides {
        let ao = export_desktop_analysis_overrides(&store.settings);
        if ao.any() {
            offered_settings.analysis_overrides = Some(ao);
        }
    }
    if prefs.reader_prefs {
        offered_settings.reader_prefs =
            Some(export_desktop_reader_prefs(reader, ts.get("reader_prefs")));
    }
    if prefs.anki_settings {
        offered_settings.anki_config = export_desktop_anki_config(ts.get("anki_config"));
    }
    if prefs.anki_known {
        offered_settings.anki_known = export_desktop_anki_known(&store.known);
    }
    if prefs.popup_settings {
        offered_settings.popup_settings =
            Some(export_desktop_popup_settings(ts.get("popup_settings")));
    }
    if prefs.mascot_sound {
        offered_settings.mascot_sound = Some(export_desktop_mascot_sound(
            &store.settings,
            ts.get("mascot_sound"),
        ));
    }
    if prefs.column_layout {
        offered_settings.column_layout = Some(export_desktop_column_layout(
            &store.columns,
            ts.get("column_layout"),
        ));
    }
    if prefs.shortcuts {
        offered_settings.shortcuts = Some(export_desktop_shortcuts(
            &store.settings,
            ts.get("shortcuts"),
        ));
    }
    if prefs.tts_prefs {
        offered_settings.tts_prefs = Some(export_desktop_tts_prefs(ts.get("tts_prefs")));
    }
    if prefs.book_style_ratings {
        let ratings = export_desktop_book_style_ratings(&store.langs);
        if ratings.any() {
            offered_settings.book_style_ratings = Some(ratings);
        }
    }
    if prefs.app_appearance {
        offered_settings.app_appearance = Some(export_desktop_app_appearance(
            &store.settings,
            ts.get("app_appearance"),
        ));
    }
    offered_settings.updated_at = ts.0.updated_at;
    relay.give(&mut offered_settings, &prefs);
    let offered_sessions = if prefs.sessions {
        reading_stats::export_newest_sessions(lan_wire::Limits::of(wire).sessions)
    } else {
        Vec::new()
    };
    let shelf_map = shelf.into_iter().map(|b| (b.id, b.path)).collect();
    let folders = sync_files::folders();
    let local_assets = folders.offers(&prefs, &tombstones, !new);
    if !new && prefs.dict_bundles {
        for title in folders.too_large(&tombstones) {
            notes.push(format!(
                "{title}: too large for this version of 夜读 on the phone. Update it to sync dictionaries of any size."
            ));
        }
    }
    Ok(SessionInput {
        offers: local,
        settings: offered_settings,
        sessions: offered_sessions,
        tombstones: tombstones.0.synced,
        shelf: shelf_map,
        books_dir: hanstat::books::dir_in(&hanstat::history::History::path()),
        audio_dir: hanstat::models::cache_dir().join("tts"),
        assets: local_assets,
        assets_dir: hanstat::models::app_dir(),
        notes,
    })
}

pub(super) fn build_transfer_plan(
    shelf: &[ShelfBook],
    revisions: &mut Revisions,
    proposal: &Proposal,
    prefs: PeerSyncPrefs,
    review_enabled: bool,
    peer_name: &str,
) -> (
    TransferPlan,
    BTreeMap<String, Option<LeftAt>>,
    Vec<SyncConflict>,
    Vec<String>,
) {
    let mut tombstones = LocalSyncTombstones::load();
    tombstones.merge_remote(&proposal.tombstones);
    let mut expected = BTreeMap::new();
    let mut upload = Vec::new();
    let mut conflicts = Vec::new();
    let mut resolved = Vec::new();

    for offer in &proposal.upload {
        let local = shelf.iter().find(|b| b.id == offer.id);
        let suppressed_new =
            local.is_none() && tombstones.is_auto_download_suppressed(&offer.id, offer.added_at);
        let deleted_local = local.is_some() && tombstones.should_delete_local_book(&offer.id);
        if suppressed_new || deleted_local {
            continue;
        }
        let place = match local {
            Some(book) => resolve_desktop_place(revisions, &offer.id, &book.path),
            None => revisions.get(&offer.id),
        };
        let left = reading_stats::left_at(&offer.id);
        expected.insert(offer.id.clone(), left);
        let file =
            prefs.book_files && offer.bytes.is_some() && local.is_none_or(|b| !b.path.is_file());
        let mut accept_place = false;
        let reset_ts = tombstones
            .synced
            .book_resets
            .get(&offer.id)
            .copied()
            .unwrap_or(0);
        if prefs.places
            && let Some(incoming) = &offer.place
            && (reset_ts == 0 || incoming.updated_at > reset_ts)
        {
            let mut change = lan::compare_places(place.as_ref(), incoming);
            if place.is_none() && left.is_some() {
                change = PlaceChange::Conflict;
            }
            if change == PlaceChange::Conflict && local.is_some() {
                conflicts.push(SyncConflict {
                    book_id: offer.id.clone(),
                    title: offer.title.clone(),
                    source_device: peer_name.to_owned(),
                    local_chapter: left.map_or(0, |p| p.spine as usize + 1),
                    remote_chapter: incoming.locator.spine as usize + 1,
                    remote_place: incoming.clone(),
                    dropbox: false,
                });
            } else {
                if change == PlaceChange::Same {
                    resolved.push(offer.id.clone());
                }
                accept_place = matches!(change, PlaceChange::Apply | PlaceChange::Same)
                    && (local.is_some() || file);
            }
        }
        let missing_audio: Vec<String> =
            if prefs.audio && !offer.audio_files.is_empty() && (local.is_some() || file) {
                let existing_audio = local
                    .map(|b| crate::tts_engine::collect_book_audio_files(&offer.id, &b.path))
                    .unwrap_or_default();
                let offer_ts = offer
                    .added_at
                    .max(offer.place.as_ref().map_or(0, |p| p.updated_at));
                offer
                    .audio_files
                    .iter()
                    .filter(|af| {
                        !tombstones
                            .synced
                            .is_audio_deleted(&offer.id, &af.path, offer_ts)
                            && existing_audio
                                .get(&af.path)
                                .and_then(|p| p.metadata().ok())
                                .is_none_or(|m| m.len() != af.bytes)
                    })
                    .map(|af| af.path.clone())
                    .collect()
            } else {
                Vec::new()
            };
        let want_analysis = prefs.book_analysis
            && (local.is_some() || file)
            && offer.analysis.as_ref().is_some_and(|incoming_meta| {
                let cur_meta =
                    hanstat_sync::analysis::read_analysis_meta(&synced_analysis_path(&offer.id));
                incoming_meta.beats_opt(cur_meta.as_ref())
            });
        let choice = Choice {
            id: offer.id.clone(),
            file,
            place: accept_place,
            options: prefs.shelf && offer.options.is_some() && (local.is_some() || file),
            shelf: prefs.shelf && offer.shelf.is_some() && (local.is_some() || file),
            saved_items: prefs.saved_items
                && offer.saved_items.as_ref().is_some_and(|i| !i.is_empty()),
            audio_files: missing_audio,
            analysis: want_analysis,
        };
        if choice.selected() {
            upload.push(choice);
        }
    }

    let local_ts = SettingsSyncTimestamps::load();
    let allowed_settings = prefs.settings_choice();
    let download_settings = proposal.download_settings.and(allowed_settings);
    let take_scalar = |key: &str, allowed: bool, present: bool, downloaded: bool| -> bool {
        if !allowed || !present || downloaded {
            return false;
        }
        let rts = proposal.upload_settings.edit_time(key);
        local_ts.should_apply(key, rts)
    };
    let upload_settings = SettingsChoice {
        direction: take_scalar(
            "direction",
            allowed_settings.direction,
            proposal.upload_settings.direction.is_some(),
            download_settings.direction,
        ),
        typography: take_scalar(
            "typography",
            allowed_settings.typography,
            proposal.upload_settings.typography.is_some(),
            download_settings.typography,
        ),
        theme: take_scalar(
            "theme",
            allowed_settings.theme,
            proposal.upload_settings.theme.is_some(),
            download_settings.theme,
        ),
        dict_order: take_scalar(
            "dict_order",
            allowed_settings.dict_order,
            proposal.upload_settings.dictionaries.is_some(),
            download_settings.dict_order,
        ),
        dict_enabled: take_scalar(
            "dict_enabled",
            allowed_settings.dict_enabled,
            proposal.upload_settings.dictionaries.is_some(),
            download_settings.dict_enabled,
        ),
        vocabulary: allowed_settings.vocabulary && proposal.upload_settings.vocabulary.is_some(),
        tracker: take_scalar(
            "tracker",
            allowed_settings.tracker,
            proposal.upload_settings.tracker.is_some(),
            download_settings.tracker,
        ),
        custom_columns: allowed_settings.custom_columns
            && proposal.upload_settings.custom_columns.is_some(),
        skip_hapax: take_scalar(
            "skip_hapax",
            allowed_settings.skip_hapax,
            proposal.upload_settings.skip_hapax.is_some(),
            download_settings.skip_hapax,
        ),
        lastingtales: allowed_settings.lastingtales
            && proposal.upload_settings.lastingtales.is_some(),
        studied_languages: take_scalar(
            "studied_languages",
            allowed_settings.studied_languages,
            proposal.upload_settings.studied_languages.is_some(),
            download_settings.studied_languages,
        ),
        reading_plan: allowed_settings.reading_plan
            && proposal.upload_settings.reading_plan.is_some(),
        analysis_overrides: allowed_settings.analysis_overrides
            && proposal.upload_settings.analysis_overrides.is_some(),
        hidden_recent: allowed_settings.hidden_recent
            && proposal.upload_settings.hidden_recent.is_some(),
        goal_history: allowed_settings.goal_history
            && proposal.upload_settings.goal_history.is_some(),
        custom_themes: allowed_settings.custom_themes
            && proposal.upload_settings.custom_themes.is_some(),
        reader_presets: allowed_settings.reader_presets
            && proposal.upload_settings.reader_presets.is_some(),
        catalogues: allowed_settings.catalogues && proposal.upload_settings.catalogues.is_some(),
        anki_settings: take_scalar(
            "anki_config",
            allowed_settings.anki_settings,
            proposal.upload_settings.anki_config.is_some(),
            download_settings.anki_settings,
        ),
        anki_known: allowed_settings.anki_known && proposal.upload_settings.anki_known.is_some(),
        popup_settings: take_scalar(
            "popup_settings",
            allowed_settings.popup_settings,
            proposal.upload_settings.popup_settings.is_some(),
            download_settings.popup_settings,
        ),
        reader_prefs: take_scalar(
            "reader_prefs",
            allowed_settings.reader_prefs,
            proposal.upload_settings.reader_prefs.is_some(),
            download_settings.reader_prefs,
        ),
        reading_speeds: take_scalar(
            "reading_speeds",
            allowed_settings.reading_speeds,
            proposal.upload_settings.reading_speeds.is_some(),
            download_settings.reading_speeds,
        ),
        saved_words: allowed_settings.saved_words && proposal.upload_settings.saved_words.is_some(),
        comics: allowed_settings.comics && proposal.upload_settings.comics.is_some(),
        mascot_sound: take_scalar(
            "mascot_sound",
            allowed_settings.mascot_sound,
            proposal.upload_settings.mascot_sound.is_some(),
            download_settings.mascot_sound,
        ),
        column_layout: take_scalar(
            "column_layout",
            allowed_settings.column_layout,
            proposal.upload_settings.column_layout.is_some(),
            download_settings.column_layout,
        ),
        shortcuts: take_scalar(
            "shortcuts",
            allowed_settings.shortcuts,
            proposal
                .upload_settings
                .shortcuts
                .as_ref()
                .and_then(lan::ShortcutsSync::effective_desktop)
                .is_some(),
            download_settings.shortcuts,
        ),
        dict_manifest: take_scalar(
            "dict_manifest",
            allowed_settings.dict_manifest,
            proposal.upload_settings.dict_manifest.is_some(),
            download_settings.dict_manifest,
        ),
        tts_prefs: take_scalar(
            "tts_prefs",
            allowed_settings.tts_prefs,
            proposal.upload_settings.tts_prefs.is_some(),
            download_settings.tts_prefs,
        ),
        book_style_ratings: allowed_settings.book_style_ratings
            && proposal.upload_settings.book_style_ratings.is_some(),
        user_dict_overrides: allowed_settings.user_dict_overrides
            && proposal.upload_settings.user_dict_overrides.is_some(),
        app_appearance: take_scalar(
            "app_appearance",
            allowed_settings.app_appearance,
            proposal.upload_settings.app_appearance.is_some(),
            download_settings.app_appearance,
        ),
    };
    let download_assets: Vec<String> = proposal
        .download_assets
        .iter()
        .filter(|k| {
            k.split_once('/')
                .is_some_and(|(kind, _)| hanstat::dict::sync_files::has_kind(&prefs, kind))
        })
        .cloned()
        .collect();
    let ours: Vec<lan::AssetOffer> = sync_files::folders()
        .offers(&prefs, &tombstones, false)
        .into_iter()
        .map(|a| a.offer)
        .collect();
    // Pictures of books that are not here would only be deleted again.
    let mut pictures = hanstat::covers::used_pictures().unwrap_or_default();
    let here = |o: &&Offer| {
        shelf.iter().any(|b| b.id == o.id) || upload.iter().any(|p| p.id == o.id && p.file)
    };
    pictures.extend(lan::cover_pictures(
        proposal
            .upload
            .iter()
            .filter(here)
            .filter_map(|o| o.shelf.as_ref()),
        proposal.upload_settings.comics.as_ref(),
    ));
    let theirs: Vec<lan::AssetOffer> = proposal
        .upload_assets
        .iter()
        .filter(|a| hanstat::dict::sync_files::has_kind(&prefs, &a.kind))
        .filter(|a| {
            let picture = a.name.strip_suffix(".jpg");
            a.kind != "cover" || picture.is_some_and(|p| pictures.contains(p))
        })
        .cloned()
        .collect();
    let upload_assets =
        hanstat::dict::bundle::wanted(&ours, &theirs, &tombstones, &proposal.tombstones);
    let plan = TransferPlan {
        progress: prefs.progress_mask() & proposal.progress,
        review: prefs.review_mask(review_enabled) & proposal.review,
        download: proposal.download.clone(),
        upload,
        download_settings,
        upload_settings,
        download_sessions: prefs.sessions && proposal.download_sessions,
        upload_sessions: prefs.sessions && !proposal.upload_sessions.is_empty(),
        download_assets,
        upload_assets,
        ..Default::default()
    };
    (plan, expected, conflicts, resolved)
}

pub(super) fn apply_lan_transfer(
    store: &mut YeduStore,
    applied: AppliedTransfer,
    prefs: &PeerSyncPrefs,
    (peer_name, offered): (&str, &[Offer]),
    proposal_upload: &[Offer],
    expected: &BTreeMap<String, Option<LeftAt>>,
    out: &mut LanPollOutcome,
) -> Receipt {
    let AppliedTransfer {
        mut plan,
        files,
        phone,
        errors,
        positions,
        options,
        shelf,
        saved_items,
        settings,
        sessions,
        tombstones: incoming_tombstones,
        audio_files_stored,
        analyses,
        assets_stored,
        review_items,
        review_media,
    } = applied;
    // The local user can edit settings while large files are in flight.
    let now = SettingsSyncTimestamps::load();
    let choice = &mut plan.upload_settings;
    let newer = |key| now.should_apply(key, settings.edit_time(key));
    choice.direction &= newer("direction");
    choice.typography &= newer("typography");
    choice.theme &= newer("theme");
    choice.dict_order &= newer("dict_order");
    choice.dict_enabled &= newer("dict_enabled");
    choice.tracker &= newer("tracker");
    choice.skip_hapax &= newer("skip_hapax");
    choice.studied_languages &= newer("studied_languages");
    choice.anki_settings &= newer("anki_config");
    choice.popup_settings &= newer("popup_settings");
    choice.reader_prefs &= newer("reader_prefs");
    choice.reading_speeds &= newer("reading_speeds");
    choice.mascot_sound &= newer("mascot_sound");
    choice.column_layout &= newer("column_layout");
    choice.tts_prefs &= newer("tts_prefs");
    choice.app_appearance &= newer("app_appearance");
    choice.dict_manifest &= newer("dict_manifest");
    choice.shortcuts &= newer("shortcuts");
    let mut desktop = Receipt {
        errors,
        audio_files: audio_files_stored,
        assets: assets_stored.len() as u32,
        review_items,
        review_media,
        ..Receipt::default()
    };
    if !analyses.is_empty() {
        for (book_id, bytes) in analyses {
            match import_synced_analysis_to_desktop(&book_id, &bytes) {
                Ok(true) => {
                    desktop.analyses = desktop.analyses.saturating_add(1);
                    out.need_recompute = true;
                }
                Ok(false) => {
                    desktop.analyses = desktop.analyses.saturating_add(1);
                }
                Err(e) => desktop.errors.push(format!("{book_id}: analysis: {e}")),
            }
        }
    }
    out.need_dict_reload |= assets_stored.iter().any(|a| a.kind == "dict_bundle");
    out.need_fonts_reload |= assets_stored.iter().any(|a| a.kind == "font");
    out.need_review_reload |= review_items > 0 || review_media > 0 || plan.review != 0;

    let mut tombstones = LocalSyncTombstones::load();
    let mut forgotten = Vec::new();
    let prev_stats_reset = tombstones.synced.stats_reset_at;
    let prev_book_resets = tombstones.synced.book_resets.clone();
    tombstones.merge_remote(&incoming_tombstones);

    // Apply incoming book resets & global stats reset before merging new sessions/places.
    let mut stats_pruned = false;
    if tombstones.synced.stats_reset_at > prev_stats_reset {
        stats_pruned |= reading_stats::prune_all_sessions_before(tombstones.synced.stats_reset_at);
    }
    for (bid, &reset_ts) in &tombstones.synced.book_resets {
        let prev = prev_book_resets.get(bid).copied().unwrap_or(0);
        if reset_ts > prev {
            let pruned_sessions = reading_stats::prune_book_sessions_before(bid, reset_ts);
            let cleared_place = reading_stats::clear_place_if_older(bid, reset_ts);
            if cleared_place {
                forgotten.push(bid.clone());
            }
            if pruned_sessions || cleared_place {
                stats_pruned = true;
                out.reset_book_ids.push(bid.clone());
            }
        }
    }
    if stats_pruned {
        if let Err(e) = reading_stats::save() {
            desktop.errors.push(e);
        }
        out.need_recompute = true;
    }

    // Apply incoming global book deletion tombstones to existing local books (Chinese & Korean).
    for entry in store.history.all() {
        if tombstones.should_delete_local_book(&entry.id) {
            out.deleted_book_ids.push(entry.id.clone());
        }
    }
    let deleted_set: HashSet<&str> = out.deleted_book_ids.iter().map(String::as_str).collect();

    // Apply incoming saved-item deletion tombstones.
    for (bid, del_map) in &tombstones.synced.deleted_saved_items {
        if lan_saved::prune_deleted(bid, del_map).unwrap_or(false) {
            out.need_bookmarks_reload = true;
        }
    }
    // Apply incoming single-session discard tombstones even if incoming sessions list is empty.
    if !tombstones.synced.deleted_sessions.is_empty()
        && reading_stats::prune_deleted_sessions(&tombstones.synced.deleted_sessions)
    {
        if let Err(e) = reading_stats::save() {
            desktop.errors.push(e);
        }
        out.need_recompute = true;
    }
    // A replaced book moves to its new file once that is here
    // (`YeduApp::follow_replacements`).
    for (old, new) in tombstones.replaced_books() {
        out.need_recompute |= [old, new].iter().all(|id| store.history.find(id).is_some());
    }
    // Prune locally cached audio & synced assets superseded by incoming tombstones.
    prune_local_audio_for_tombstones(&tombstones.synced);
    if sync_files::folders().apply_marks(
        &mut tombstones,
        |kind| hanstat::dict::sync_files::has_kind(prefs, kind),
        sync_files::is_synced,
    ) {
        out.need_dict_reload = true;
    }
    hanstat::dict::sync_files::note_received(&mut tombstones, &assets_stored);

    let offer_added_at: HashMap<&str, u64> = proposal_upload
        .iter()
        .map(|o| (o.id.as_str(), o.added_at))
        .collect();

    for book in files {
        let peer_added = offer_added_at.get(book.id.as_str()).copied().unwrap_or(0);
        if tombstones.is_auto_download_suppressed(&book.id, peer_added) {
            continue;
        }
        tombstones.record_book_synced_import(&book.id, peer_added);
        if let Some(existing) = store.history.find(&book.id).cloned() {
            if existing.path.is_file() {
                desktop.stored.push(book.id);
                continue;
            }
            let mut entry = existing;
            entry.path = book.path;
            if let Err(e) = store.history.record(entry, false) {
                desktop.errors.push(e);
                continue;
            }
            out.need_recompute = true;
        } else {
            note_arriving(&book.id, &book.path);
            out.import_paths.push(book.path);
        }
        desktop.stored.push(book.id);
    }

    if let Err(e) = Relay::update(|relay| {
        relay.take(&settings, prefs);
        for (id, opts) in &options {
            relay.take_options(id, opts);
        }
    }) {
        desktop.errors.push(e);
    }
    let mut options_failed = BTreeSet::new();
    for (id, opts) in options {
        let local_opts_ts = store
            .settings
            .book_inputs_updated
            .get(&id)
            .copied()
            .unwrap_or(0);
        let missing = !store.settings.book_inputs.contains_key(&id);
        if !lan::should_apply_book_setting(missing, local_opts_ts, opts.updated_at) {
            desktop.options.push(id);
            continue;
        }
        let before = store
            .settings
            .book_inputs
            .get(&id)
            .copied()
            .unwrap_or_default();
        let before_ts = store.settings.book_inputs_updated.get(&id).copied();
        let input = hanstat::extract::InputOptions {
            encoding: opts.encoding,
            language: opts.language,
        };
        store.settings.set_inputs_for(&id, input);
        if opts.updated_at > 0 {
            store
                .settings
                .book_inputs_updated
                .insert(id.clone(), opts.updated_at);
        }
        match store.settings.save() {
            Ok(()) => desktop.options.push(id),
            Err(e) => {
                store.settings.set_inputs_for(&id, before);
                match before_ts {
                    Some(t) => {
                        store.settings.book_inputs_updated.insert(id.clone(), t);
                    }
                    None => {
                        store.settings.book_inputs_updated.remove(&id);
                    }
                }
                options_failed.insert(id);
                desktop.errors.push(e);
            }
        }
    }

    let mut known_dirty = false;
    let mut lan_settings_dirty = false;
    for (id, meta) in shelf {
        let mut applied_any = false;
        let mut failed = false;
        if meta.series.is_some() || meta.series_cleared {
            let local_ser_ts = store
                .settings
                .book_series
                .get(&id)
                .map_or(0, |s| s.updated_at);
            let missing = !store.settings.book_series.contains_key(&id);
            if lan::should_apply_book_setting(missing, local_ser_ts, meta.series_at) {
                store.settings.book_series.insert(
                    id.clone(),
                    hanstat::settings::BookSeriesOverride {
                        series: if meta.series_cleared {
                            None
                        } else {
                            meta.series.clone()
                        },
                        series_index_tenths: if meta.series_cleared {
                            None
                        } else {
                            meta.series_index_tenths
                        },
                        updated_at: meta.series_at,
                    },
                );
                lan_settings_dirty = true;
                applied_any = true;
                out.need_recompute = true;
            }
        }
        if let Some(author) = &meta.author
            && store.merge_author(&id, author, meta.author_at)
        {
            lan_settings_dirty = true;
            applied_any = true;
            out.need_recompute = true;
        }
        if let Some(cover) = &meta.cover {
            match hanstat::covers::store().merge(&id, cover) {
                Ok(new) => applied_any |= new,
                Err(e) => desktop.errors.push(e),
            }
        }
        if let Some(entry) = store.history.find(&id).cloned() {
            if let Some(title) = meta
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                && (entry.title != title || meta.title_at > 0)
            {
                let local_title_ts = store
                    .settings
                    .book_titles_updated
                    .get(&id)
                    .copied()
                    .unwrap_or(0);
                if lan::should_apply_scalar_setting(local_title_ts, meta.title_at) {
                    match store.rename(&id, title, meta.title_at) {
                        Ok(()) => {
                            lan_settings_dirty = true;
                            known_dirty = true;
                            applied_any = true;
                            out.need_recompute = true;
                        }
                        Err(e) => {
                            desktop.errors.push(e);
                            failed = true;
                        }
                    }
                }
            }
            if let Some(mark) = meta.script
                && crate::script_view::SavedState::merge(&id, mark)
            {
                applied_any = true;
            }
            if let Some(read) = meta.read {
                // Shelf marks carry no time: `Some(false)` NEVER unsets a local read mark
                // (unmarking propagates exclusively via `unmarked_read` tombstones).
                if read
                    && store.known.read_book(&id).is_none()
                    && !tombstones.synced.unmarked_read.contains_key(&id)
                {
                    let mut rb = hanstat::known::ReadBook {
                        id: id.clone(),
                        title: entry.title.clone(),
                        read: 0, // A shelf flag has no mark timestamp.
                        no_words: true,
                        ..Default::default()
                    };
                    rb.set_lang(entry.stats.language.lang());
                    store.known.set_read(rb);
                    known_dirty = true;
                    applied_any = true;
                }
            }
        } else if let Some(true) = meta.read
            && store.known.read_book(&id).is_none()
            && !tombstones.synced.unmarked_read.contains_key(&id)
        {
            // Newly uploaded book awaiting background analysis: still record its read state now.
            store.known.set_read(hanstat::known::ReadBook {
                id: id.clone(),
                korean: false,
                title: meta.title.clone().unwrap_or_default(),
                read: 0,
                no_words: true,
                ..Default::default()
            });
            known_dirty = true;
            applied_any = true;
        }
        if !failed
            && (applied_any
                || meta.read.is_some()
                || meta.title.is_some()
                || meta.series.is_some()
                || meta.series_cleared)
        {
            desktop.shelf.push(id);
        }
    }
    if lan_settings_dirty && let Err(e) = store.settings.save() {
        desktop.errors.push(e);
    }

    for (id, items) in saved_items {
        if deleted_set.contains(id.as_str()) {
            continue;
        }
        let del_map = tombstones.synced.deleted_saved_items.get(&id);
        match lan_saved::merge_book_with_tombstones(&id, &items, del_map) {
            Ok(changed) => {
                // The phone sends all its notes each time; only news is reported.
                if changed {
                    out.need_bookmarks_reload = true;
                    desktop.saved_items.push(id);
                }
            }
            Err(e) => desktop.errors.push(e),
        }
    }

    if plan.upload_settings.direction
        || plan.upload_settings.typography
        || plan.upload_settings.theme
        || plan.upload_settings.reader_prefs
    {
        desktop.settings.direction = plan.upload_settings.direction && settings.direction.is_some();
        desktop.settings.typography =
            plan.upload_settings.typography && settings.typography.is_some();
        desktop.settings.theme = plan.upload_settings.theme && settings.theme.is_some();
        desktop.settings.reader_prefs =
            plan.upload_settings.reader_prefs && settings.reader_prefs.is_some();
        out.sync_layout_across_form_factors = prefs.sync_layout_across_form_factors;
        out.applied_reader_settings = Some((settings.clone(), plan.upload_settings));
    }

    if (plan.upload_settings.dict_order || plan.upload_settings.dict_enabled)
        && let Some(dict_cfg) = &settings.dictionaries
    {
        match apply_dictionary_config(
            dict_cfg,
            plan.upload_settings.dict_order,
            plan.upload_settings.dict_enabled,
        ) {
            Ok(()) => {
                out.need_dict_reload = true;
                desktop.settings.dict_order = plan.upload_settings.dict_order;
                desktop.settings.dict_enabled = plan.upload_settings.dict_enabled;
            }
            Err(e) => desktop.errors.push(e),
        }
    }

    if plan.upload_settings.vocabulary
        && let Some(vocab_cfg) = &settings.vocabulary
    {
        merge_vocabulary_config(&mut store.known, vocab_cfg, &tombstones);
        known_dirty = true;
        let lookups: Vec<_> = vocab_cfg
            .lookups
            .iter()
            .map(|l| {
                (
                    l.lang(),
                    reading_stats::LookedUp {
                        word: l.word.clone(),
                        count: l.count,
                        first: l.first,
                        last: l.last,
                        book: l.book.clone(),
                    },
                )
            })
            .collect();
        if reading_stats::merge_lookups(&lookups) > 0
            && let Err(e) = reading_stats::save()
        {
            desktop.errors.push(e);
        }
        desktop.settings.vocabulary = true;
    }

    // Read marks taken away on any device stay away, whichever source brought them.
    if tombstones.prune_unmarked_read(&mut store.known) {
        known_dirty = true;
    }
    if known_dirty {
        if let Err(e) = store.known.save() {
            desktop
                .errors
                .push(format!("Could not save known words: {e}"));
        }
        out.need_recompute = true;
    }

    // Dated goals first: the current goal then adds a day only if it differs.
    if plan.upload_settings.goal_history
        && let Some(ref gh) = settings.goal_history
    {
        match reading_stats::merge_goal_history_sync(gh) {
            Ok(changed) => {
                if changed {
                    out.need_recompute = true;
                }
                desktop.settings.goal_history = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.tracker
        && let Some(tracker) = settings.tracker.clone()
    {
        match reading_stats::apply_tracker_sync_settings(
            tracker,
            settings.updated_at.get("tracker").copied().unwrap_or(0),
        ) {
            Ok(()) => desktop.settings.tracker = true,
            Err(e) => desktop.errors.push(e),
        }
    }

    if plan.upload_settings.custom_columns
        && let Some(cols_sync) = &settings.custom_columns
    {
        if merge_custom_columns_sync(&mut store.columns, cols_sync) {
            if let Err(e) = store.columns.save() {
                desktop.errors.push(e);
            } else {
                desktop.settings.custom_columns = true;
            }
        } else {
            desktop.settings.custom_columns = true;
        }
    }

    if plan.upload_settings.skip_hapax
        && let Some(skip) = settings.skip_hapax
    {
        if store.settings.skip_hapax != skip {
            store.settings.skip_hapax = skip;
            if let Err(e) = store.settings.save() {
                desktop.errors.push(e);
            } else {
                out.need_recompute = true;
            }
        }
        desktop.settings.skip_hapax = true;
    }

    if plan.upload_settings.studied_languages
        && let Some(ref tags) = settings.studied_languages
    {
        let parsed = hanstat::settings::Settings::parse_studied_language_tags(tags);
        let rts = settings
            .updated_at
            .get("studied_languages")
            .copied()
            .unwrap_or(0);
        if (!parsed.is_empty() || rts > 0) && store.settings.studied_languages != parsed {
            store.settings.studied_languages = parsed.clone();
            store.settings.mark_languages_prompted(parsed);
            if let Err(e) = store.settings.save() {
                desktop.errors.push(e);
            }
        }
        desktop.settings.studied_languages = true;
    }

    if plan.upload_settings.lastingtales
        && let Some(lt_sync) = &settings.lastingtales
    {
        let mut ts = SettingsSyncTimestamps::load();
        match apply_lastingtales_sync(&mut store.settings, lt_sync, &mut ts) {
            Ok(lt_changed) => {
                if lt_changed {
                    out.need_lt_reload = true;
                }
                ts.merge_and_save();
                desktop.settings.lastingtales = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }

    if plan.upload_settings.saved_words
        && let Some(ref sw) = settings.saved_words
    {
        match crate::saved_words::merge_sync(sw) {
            Ok(changed) => {
                if changed {
                    out.need_saved_words_reload = true;
                }
                desktop.settings.saved_words = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.comics
        && let Some(ref comics) = settings.comics
    {
        match hanstat::comics::sync_in(comics) {
            Ok(changed) => {
                out.need_comics_reload |= changed;
                desktop.settings.comics = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.hidden_recent
        && let Some(ref hr) = settings.hidden_recent
    {
        match reading_stats::merge_hidden_recent_sync(hr) {
            Ok(_) => desktop.settings.hidden_recent = true,
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.custom_themes
        && let Some(ref ct) = settings.custom_themes
    {
        match merge_desktop_custom_themes(ct) {
            Ok(changed) => {
                if changed {
                    out.need_custom_themes_reload = true;
                }
                desktop.settings.custom_themes = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.reader_presets
        && let Some(ref rp) = settings.reader_presets
    {
        match merge_desktop_reader_presets(rp) {
            Ok(changed) => {
                if changed {
                    out.need_reader_presets_reload = true;
                }
                desktop.settings.reader_presets = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.reading_plan
        && let Some(ref rp) = settings.reading_plan
    {
        let book_langs: BTreeMap<String, String> = store
            .history
            .all()
            .map(|e| (e.id.clone(), e.stats.language.lang().tag().to_owned()))
            .collect();
        match merge_desktop_reading_plan(rp, &book_langs) {
            Ok(changed) => {
                if changed {
                    out.need_recompute = true;
                }
                desktop.settings.reading_plan = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.analysis_overrides
        && let Some(ref ao) = settings.analysis_overrides
    {
        let merged = merge_desktop_analysis_overrides(&mut store.settings, ao);
        let mut hist_dirty = false;
        for (bid, sections) in merged.applied_sections {
            match store.history.set_sections(&bid, sections) {
                Ok(changed) => hist_dirty |= changed,
                Err(e) => desktop.errors.push(e),
            }
        }
        if merged.changed
            || !merged.applied_opts.is_empty()
            || !merged.applied_segmenters.is_empty()
            || hist_dirty
        {
            if let Err(e) = store.settings.save() {
                desktop.errors.push(e);
            } else {
                out.need_recompute = true;
            }
        }
        desktop.settings.analysis_overrides = true;
    }
    if plan.upload_settings.catalogues
        && let Some(ref cats) = settings.catalogues
    {
        let local_books_map: BTreeMap<String, (String, PathBuf)> = collect_shelf(shelf_rows(store))
            .into_iter()
            .map(|b| (b.id, (b.title, b.path)))
            .collect();
        let mut merged_cats = load_desktop_catalogue_registry(&local_books_map);
        let (cats_changed, rekeys) = merged_cats.merge_with_rekeys(cats);
        if cats_changed && let Err(e) = save_desktop_catalogue_registry(&merged_cats) {
            desktop.errors.push(e);
        }
        let now_ms = now_unix_ms();
        for (loser, winner) in rekeys {
            tombstones.record_book_rekeyed(&loser, &winner, now_ms);
            out.need_recompute |= local_books_map.contains_key(&loser);
        }
        desktop.settings.catalogues = true;
    }
    if plan.upload_settings.reading_speeds
        && let Some(ref rs_sync) = settings.reading_speeds
    {
        apply_desktop_word_forms(&mut store.known, rs_sync);
        if apply_desktop_reading_speeds(&mut store.settings, rs_sync) {
            if let Err(e) = store.settings.save() {
                desktop.errors.push(e);
            } else {
                out.need_recompute = true;
            }
        }
        desktop.settings.reading_speeds = true;
    }
    if plan.upload_settings.anki_settings
        && let Some(ref anki_sync) = settings.anki_config
    {
        match apply_desktop_anki_config(anki_sync) {
            Ok(_) => desktop.settings.anki_settings = true,
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.anki_known
        && let Some(ref anki_known) = settings.anki_known
    {
        match merge_remote_anki_known(anki_known) {
            Ok(changed) => {
                out.need_recompute |= changed;
                desktop.settings.anki_known = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.popup_settings
        && let Some(ref pop_sync) = settings.popup_settings
    {
        if apply_desktop_popup_settings(pop_sync) {
            out.need_dict_reload = true;
        }
        desktop.settings.popup_settings = true;
    }
    if plan.upload_settings.mascot_sound
        && let Some(ref ms) = settings.mascot_sound
    {
        if apply_desktop_mascot_sound(&mut store.settings, ms)
            && let Err(e) = store.settings.save()
        {
            desktop.errors.push(e);
        }
        desktop.settings.mascot_sound = true;
    }
    if plan.upload_settings.shortcuts
        && let Some(ref sc) = settings.shortcuts
    {
        if apply_desktop_shortcuts(&mut store.settings, sc)
            && let Err(e) = store.settings.save()
        {
            desktop.errors.push(e);
        }
        desktop.settings.shortcuts = true;
    }
    if plan.upload_settings.column_layout
        && let Some(ref cl) = settings.column_layout
    {
        if apply_desktop_column_layout(&mut store.columns, cl)
            && let Err(e) = store.columns.save()
        {
            desktop.errors.push(e);
        }
        desktop.settings.column_layout = true;
    }
    if plan.upload_settings.tts_prefs
        && let Some(ref tp) = settings.tts_prefs
    {
        if apply_desktop_tts_prefs(tp) {
            out.need_tts_reload = true;
        }
        desktop.settings.tts_prefs = true;
    }
    if plan.upload_settings.book_style_ratings
        && let Some(ref ratings) = settings.book_style_ratings
    {
        match merge_desktop_book_style_ratings(ratings) {
            Ok(changed) => {
                out.need_recompute |= changed;
                desktop.settings.book_style_ratings = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.app_appearance
        && let Some(ref app_app) = settings.app_appearance
    {
        if apply_desktop_app_appearance(&mut store.settings, app_app)
            && let Err(e) = store.settings.save()
        {
            desktop.errors.push(e);
        }
        desktop.settings.app_appearance = true;
    }

    // Persist incoming scalar setting timestamps so subsequent syncs know what won.
    {
        let mut ts = SettingsSyncTimestamps::load();
        for (choice_on, key) in [
            (desktop.settings.direction, "direction"),
            (desktop.settings.typography, "typography"),
            (
                desktop.settings.direction || desktop.settings.typography,
                "layout:desktop",
            ),
            (desktop.settings.theme, "theme"),
            (desktop.settings.dict_order, "dict_order"),
            (desktop.settings.dict_enabled, "dict_enabled"),
            (desktop.settings.tracker, "tracker"),
            (desktop.settings.skip_hapax, "skip_hapax"),
            (desktop.settings.studied_languages, "studied_languages"),
            (desktop.settings.anki_settings, "anki_config"),
            (desktop.settings.popup_settings, "popup_settings"),
            (desktop.settings.reader_prefs, "reader_prefs"),
            (desktop.settings.reading_speeds, "reading_speeds"),
            (desktop.settings.mascot_sound, "mascot_sound"),
            (desktop.settings.column_layout, "column_layout"),
            (desktop.settings.shortcuts, "shortcuts"),
            (desktop.settings.dict_manifest, "dict_manifest"),
            (desktop.settings.tts_prefs, "tts_prefs"),
            (desktop.settings.app_appearance, "app_appearance"),
        ] {
            if choice_on {
                ts.adopt(key, settings.edit_time(key));
            }
        }
        ts.merge_and_save();
    }

    if plan.upload_sessions && !sessions.is_empty() {
        match reading_stats::merge_sync_sessions_with_tombstones(&sessions, &tombstones.synced) {
            Ok(count) => desktop.sessions = count as u32,
            Err(e) => desktop.errors.push(e),
        }
    }

    let mut accepted = Vec::new();
    for (id, offset) in positions {
        if options_failed.contains(&id) || deleted_set.contains(id.as_str()) {
            continue;
        }
        let reset_ts = tombstones.synced.book_resets.get(&id).copied().unwrap_or(0);
        let same_as_expected = match (
            expected.get(&id).copied().flatten(),
            reading_stats::left_at(&id),
        ) {
            (Some(a), Some(b)) => a.same_location(b),
            (None, None) => true,
            _ => false,
        };
        if !same_as_expected {
            desktop
                .errors
                .push("A desktop reading position changed during sync and was kept.".to_owned());
            continue;
        }
        let incoming = proposal_upload
            .iter()
            .find(|book| book.id == id)
            .and_then(|book| book.place.clone());
        if let Some(place) = incoming {
            if reset_ts > 0 && place.updated_at <= reset_ts {
                continue;
            }
            accepted.push((id, place, offset));
        }
    }

    if let Err(e) = LocalSyncTombstones::update(|disk| disk.absorb(&tombstones)) {
        desktop
            .errors
            .push(format!("Could not save what was deleted: {e}"));
    }

    // On the file as it is now: the reader or Dropbox may have changed it
    // since this sync began.
    let mut new_left_places: Vec<lan::LeftPlace> = Vec::new();
    let saved = Revisions::update(|revs| {
        for id in &forgotten {
            revs.forget(id);
        }
        let mut any_accepted = false;
        for (id, mut place, _offset) in accepted {
            let here = revs.get(&id);
            let title = proposal_upload.iter().find(|o| o.id == id);
            let title = title.map_or("", |o| o.title.as_str());
            let now = now_unix_ms();
            let left = lan::LeftPlace::of(here.as_ref(), &place, (&id, title), peer_name, now);
            if let Some(here) = here
                && (here.locator, here.finished) == (place.locator, place.finished)
                && here.revision != place.revision
            {
                // The same spot: what is read on from either place is later than both.
                place.updated_at = place.updated_at.max(here.updated_at);
                lan::Place::push_history(&mut place.history, &here.revision);
            }
            let input_opts = store
                .settings
                .book_inputs
                .get(&id)
                .copied()
                .unwrap_or_default();
            let opt_key = hanstat::android_lan_core::revisions::options_key(input_opts);
            match revs.accept_deferred(&id, place, opt_key) {
                Ok(()) => {
                    desktop.places.push(id);
                    any_accepted = true;
                }
                Err(e) => desktop.errors.push(e),
            }
            if let Some(left) = left {
                new_left_places.push(left);
            }
        }
        if any_accepted && let Err(e) = reading_stats::save() {
            desktop.errors.push(e);
        }
        for id in &phone.places {
            if plan
                .download
                .iter()
                .any(|pick| pick.place && &pick.id == id)
                && let Some(place) = offered
                    .iter()
                    .find(|book| &book.id == id)
                    .and_then(|book| book.place.as_ref())
            {
                revs.acknowledge(id, &place.revision);
            }
        }
    });
    if !new_left_places.is_empty() {
        update_left_places(|places| {
            for left in new_left_places {
                places.add(left);
            }
        });
    }
    if let Err(e) = saved {
        desktop.places.clear();
        desktop
            .errors
            .push(format!("Could not save reading positions: {e}"));
    }
    store.rebuild_books_from_history();
    store.refresh_reading_summary();
    desktop
}
