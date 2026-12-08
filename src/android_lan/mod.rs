//! The desktop end of manual Android LAN sync.

mod revisions;
mod saved;
mod transport;

use crate::reading_stats::{self, LeftAt};
use crate::{App, BatchMode};
use eframe::egui::{self, Color32, RichText, Sense, Vec2, pos2};
use hanstat_reading_core::lan::{
    self, BookFormat, BookOptions, Choice, DictionaryConfig, Offer, PlaceChange, PortableSettings,
    Proposal, Receipt, SettingsChoice, ShelfMeta, TransferPlan,
};
use revisions::Revisions;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use transport::{Event, LocalOffer, Pairing};

struct ShelfBook {
    id: String,
    title: String,
    format: BookFormat,
    path: PathBuf,
}

struct Review {
    proposal: Proposal,
    selected: TransferPlan,
    expected: BTreeMap<String, Option<LeftAt>>,
    comparison: BTreeMap<String, PlaceChange>,
}

enum Phase {
    Draft,
    Pairing,
    Connected,
    Review(Box<Review>),
    Transfer(Box<Review>),
    Applying(Receipt, Receipt),
    Done(Receipt, Receipt),
    Error(String),
}

pub(crate) struct Dialog {
    phase: Phase,
    pairing: Option<Pairing>,
    interfaces: Vec<(String, Ipv4Addr)>,
    address: Option<Ipv4Addr>,
    shelf: Vec<ShelfBook>,
    chosen: BTreeSet<String>,
    share_files: bool,
    share_shelf: bool,
    share_places: bool,
    share_options: bool,
    share_saved_items: bool,
    share_direction: bool,
    share_typography: bool,
    share_theme: bool,
    share_dict_order: bool,
    share_dict_enabled: bool,
    share_vocabulary: bool,
    share_sessions: bool,
    search: String,
    offered: Vec<Offer>,
    offered_settings: PortableSettings,
    offered_sessions_count: usize,
    revisions: Revisions,
}

impl Dialog {
    pub fn new(app: &App) -> Self {
        let interfaces = transport::addresses();
        let shelf = app
            .history
            .all()
            .filter_map(|book| {
                let format = match book
                    .path
                    .extension()?
                    .to_str()?
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "epub" => BookFormat::Epub,
                    "txt" | "text" => BookFormat::Txt,
                    _ => return None,
                };
                if !lan::is_book_id(&book.id) {
                    return None;
                }
                Some(ShelfBook {
                    id: book.id.clone(),
                    title: book.title.clone(),
                    format,
                    path: book.path.clone(),
                })
            })
            .collect();
        Self {
            phase: Phase::Draft,
            pairing: None,
            address: interfaces.first().map(|(_, ip)| *ip),
            interfaces,
            shelf,
            chosen: BTreeSet::new(),
            share_files: true,
            share_shelf: true,
            share_places: true,
            share_options: false,
            share_saved_items: true,
            share_direction: true,
            share_typography: true,
            share_theme: false,
            share_dict_order: true,
            share_dict_enabled: false,
            share_vocabulary: true,
            share_sessions: true,
            search: String::new(),
            offered: Vec::new(),
            offered_settings: PortableSettings::default(),
            offered_sessions_count: 0,
            revisions: Revisions::load(),
        }
    }

    fn start(&mut self, app: &App, ctx: &egui::Context) -> Result<(), String> {
        let address = self.address.ok_or("Choose a local network interface.")?;
        let mut local = Vec::new();
        for book in self
            .shelf
            .iter()
            .filter(|book| self.chosen.contains(&book.id))
        {
            let bytes = if self.share_files {
                let size = book
                    .path
                    .metadata()
                    .map_err(|e| format!("{}: {e}", book.title))?
                    .len();
                if size == 0 || size > book.format.max_bytes() {
                    return Err(format!(
                        "{} exceeds the Android import size for this format.",
                        book.title
                    ));
                }
                Some(size)
            } else {
                None
            };
            let place = if self.share_places {
                self.revisions.get(&book.id)
            } else {
                None
            };
            let options = self.share_options.then(|| {
                let input = app.settings.inputs_for(&book.path, Some(&book.id));
                let traditional =
                    app.history
                        .find(&book.id)
                        .and_then(|row| match row.stats.variant.as_str() {
                            "Traditional" => Some(true),
                            "Simplified" => Some(false),
                            _ => None,
                        });
                BookOptions {
                    encoding: input.encoding,
                    language: input.language,
                    traditional,
                }
            });
            let shelf_meta = self.share_shelf.then(|| {
                let series = crate::book_series::meta(&book.id);
                ShelfMeta {
                    title: Some(book.title.chars().take(250).collect()),
                    series: series.as_ref().map(|m| m.name.chars().take(250).collect()),
                    series_index_tenths: series
                        .as_ref()
                        .map(|m| (m.index.clamp(0.0, 10_000.0) * 10.0).round() as u32),
                    read: Some(app.known.settings.read_book(&book.id).is_some()),
                }
            });
            let saved_items = self
                .share_saved_items
                .then(|| saved::load_book(&book.id))
                .filter(|items| !items.is_empty());
            if bytes.is_none()
                && place.is_none()
                && options.is_none()
                && shelf_meta.is_none()
                && saved_items.is_none()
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
            let offer = Offer {
                id: book.id.clone(),
                title: book.title.chars().take(250).collect(),
                filename,
                format: book.format,
                bytes,
                place,
                options,
                shelf: shelf_meta,
                saved_items,
            };
            local.push(LocalOffer {
                offer,
                path: book.path.clone(),
            });
        }
        let mut offered_settings = crate::reader::portable_settings(
            ctx,
            SettingsChoice {
                direction: self.share_direction,
                typography: self.share_typography,
                theme: self.share_theme,
                dict_order: false,
                dict_enabled: false,
                vocabulary: false,
            },
        );
        if self.share_dict_order || self.share_dict_enabled {
            offered_settings.dictionaries = export_dictionary_config();
        }
        if self.share_vocabulary {
            offered_settings.vocabulary = export_vocabulary_config(&app.known.settings);
        }
        let offered_sessions = if self.share_sessions {
            reading_stats::export_sync_sessions()
        } else {
            Vec::new()
        };
        self.offered = local.iter().map(|book| book.offer.clone()).collect();
        self.offered_settings = offered_settings.clone();
        self.offered_sessions_count = offered_sessions.len();
        self.revisions.save()?;
        let shelf = self
            .shelf
            .iter()
            .map(|book| (book.id.clone(), book.path.clone()))
            .collect();
        self.pairing = Some(Pairing::start(
            address,
            local,
            offered_settings,
            offered_sessions,
            shelf,
            app.history.books(),
            ctx.clone(),
        )?);
        self.phase = Phase::Pairing;
        Ok(())
    }

    fn proposal(&mut self, proposal: Proposal) -> Review {
        let mut expected = BTreeMap::new();
        let mut comparison = BTreeMap::new();
        let mut upload = Vec::new();
        for offer in &proposal.upload {
            let local = self.shelf.iter().find(|book| book.id == offer.id);
            let place = self.revisions.get(&offer.id);
            expected.insert(offer.id.clone(), reading_stats::left_at(&offer.id));
            let file = offer.bytes.is_some() && local.is_none_or(|book| !book.path.is_file());
            let mut accept_place = false;
            if let Some(incoming) = &offer.place {
                let changes = lan::compare_places(place.as_ref(), incoming);
                let changes = if place.is_none() && expected[&offer.id].is_some() {
                    // Legacy progress is real, even before a portable locator was recorded.
                    PlaceChange::Conflict
                } else {
                    changes
                };
                comparison.insert(offer.id.clone(), changes);
                accept_place = matches!(changes, PlaceChange::Apply | PlaceChange::Same)
                    && (local.is_some() || file);
            }
            upload.push(Choice {
                id: offer.id.clone(),
                file,
                place: accept_place,
                options: false,
                shelf: offer.shelf.is_some() && (local.is_some() || file),
                saved_items: offer.saved_items.as_ref().is_some_and(|i| !i.is_empty()),
            });
        }
        let upload_settings = SettingsChoice {
            direction: proposal.upload_settings.direction.is_some()
                && !proposal.download_settings.direction,
            typography: proposal.upload_settings.typography.is_some()
                && !proposal.download_settings.typography,
            theme: false,
            dict_order: proposal.upload_settings.dictionaries.is_some()
                && !proposal.download_settings.dict_order,
            dict_enabled: false,
            vocabulary: proposal.upload_settings.vocabulary.is_some(),
        };
        let upload_sessions = !proposal.upload_sessions.is_empty();
        let selected = TransferPlan {
            download: proposal.download.clone(),
            upload,
            download_settings: proposal.download_settings,
            upload_settings,
            download_sessions: proposal.download_sessions,
            upload_sessions,
        };
        Review {
            proposal,
            selected,
            expected,
            comparison,
        }
    }

    fn poll(&mut self, app: &mut App, ctx: &egui::Context) {
        while let Some(event) = self
            .pairing
            .as_ref()
            .and_then(|session| session.events.try_recv().ok())
        {
            match event {
                Event::Connected => self.phase = Phase::Connected,
                Event::Review { proposal, offered } => {
                    self.offered = offered;
                    self.phase = Phase::Review(Box::new(self.proposal(*proposal)))
                }
                Event::Applying(applied) => {
                    let transport::AppliedTransfer {
                        plan,
                        files,
                        phone,
                        errors,
                        positions,
                        options,
                        shelf,
                        saved_items,
                        settings,
                        sessions,
                    } = *applied;
                    let mut desktop = Receipt {
                        errors,
                        ..Receipt::default()
                    };
                    let Phase::Transfer(review) = &self.phase else {
                        return;
                    };
                    let can_queue = app
                        .batch
                        .as_ref()
                        .is_none_or(|batch| batch.mode == BatchMode::Auto);
                    let mut analyse = Vec::new();
                    for book in files {
                        if let Some(existing) = app.history.find(&book.id) {
                            if existing.path.is_file() {
                                desktop.stored.push(book.id);
                                continue;
                            }
                            let mut entry = existing.clone();
                            entry.path = book.path;
                            if let Err(error) = app.history.record(entry, false) {
                                desktop.errors.push(error);
                                continue;
                            }
                        } else if can_queue {
                            analyse.push(
                                app.batch_item(
                                    book.path
                                        .file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .into_owned(),
                                    book.path,
                                    app.default_segmenter,
                                ),
                            );
                        } else {
                            desktop.errors.push(
                                "Finish the current library analysis and sync again to add books."
                                    .to_owned(),
                            );
                            continue;
                        }
                        desktop.stored.push(book.id);
                    }
                    let mut options_failed = BTreeSet::new();
                    for (id, options) in options {
                        let before = app
                            .settings
                            .book_inputs
                            .get(&id)
                            .copied()
                            .unwrap_or_default();
                        let input = hanstat::extract::InputOptions {
                            encoding: options.encoding,
                            language: options.language,
                        };
                        app.settings.set_inputs_for(&id, input);
                        match app.settings.save() {
                            Ok(()) => desktop.options.push(id),
                            Err(error) => {
                                app.settings.set_inputs_for(&id, before);
                                options_failed.insert(id);
                                desktop.errors.push(error);
                            }
                        }
                    }
                    let mut known_dirty = false;
                    let now_secs = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    for (id, meta) in shelf {
                        let mut applied_any = false;
                        let mut failed = false;
                        let existing = app.history.find(&id).cloned();
                        if let Some(mut entry) = existing {
                            if let Some(title) = meta
                                .title
                                .as_deref()
                                .map(str::trim)
                                .filter(|t| !t.is_empty())
                                && entry.title != title
                            {
                                entry.title = title.to_owned();
                                match app.history.record(entry.clone(), false) {
                                    Ok(_) => applied_any = true,
                                    Err(error) => {
                                        desktop.errors.push(error);
                                        failed = true;
                                    }
                                }
                            }
                            if let Some(read) = meta.read {
                                if read && app.known.settings.read_book(&id).is_none() {
                                    app.known.settings.set_read(hanstat::known::ReadBook {
                                        id: id.clone(),
                                        korean: entry.stats.language.is_korean(),
                                        title: entry.title.clone(),
                                        read: now_secs,
                                        no_words: true,
                                        ..Default::default()
                                    });
                                    known_dirty = true;
                                    applied_any = true;
                                } else if !read && app.known.settings.unset_read(&id) {
                                    known_dirty = true;
                                    applied_any = true;
                                }
                            }
                        }
                        if let Some(series) = meta.series.as_deref().map(str::trim) {
                            let next = (!series.is_empty()).then(|| hanstat::series::Meta {
                                name: series.to_owned(),
                                index: meta.series_index_tenths.map_or(1.0, |t| t as f64 / 10.0),
                            });
                            crate::book_series::set_meta(&id, next);
                            applied_any = true;
                        }
                        if !failed && (applied_any || meta.read.is_some() || meta.title.is_some()) {
                            desktop.shelf.push(id);
                        }
                    }
                    if known_dirty {
                        app.known_changed(ctx);
                    }
                    for (id, items) in saved_items {
                        match saved::merge_book(&id, &items) {
                            Ok(_) => desktop.saved_items.push(id),
                            Err(error) => desktop.errors.push(error),
                        }
                    }
                    if plan.upload_settings.direction
                        || plan.upload_settings.typography
                        || plan.upload_settings.theme
                    {
                        match crate::reader::apply_portable_settings(
                            ctx,
                            &settings,
                            plan.upload_settings,
                            app.reader.as_mut(),
                        ) {
                            Ok(applied) => desktop.settings = applied,
                            Err(error) => desktop.errors.push(error),
                        }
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
                                app.app_dict.reload_after_sync();
                                desktop.settings.dict_order = plan.upload_settings.dict_order;
                                desktop.settings.dict_enabled = plan.upload_settings.dict_enabled;
                            }
                            Err(error) => desktop.errors.push(error),
                        }
                    }
                    if plan.upload_settings.vocabulary
                        && let Some(vocab_cfg) = &settings.vocabulary
                    {
                        merge_vocabulary_config(&mut app.known.settings, vocab_cfg);
                        app.known_changed(ctx);
                        let lookups: Vec<_> = vocab_cfg
                            .lookups
                            .iter()
                            .map(|l| {
                                (
                                    l.korean,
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
                            && let Err(error) = reading_stats::save()
                        {
                            desktop.errors.push(error);
                        }
                        desktop.settings.vocabulary = true;
                    }
                    if plan.upload_sessions && !sessions.is_empty() {
                        match reading_stats::merge_sync_sessions(&sessions) {
                            Ok(count) => desktop.sessions = count as u32,
                            Err(error) => desktop.errors.push(error),
                        }
                    }
                    for (id, offset) in positions {
                        if options_failed.contains(&id) {
                            continue;
                        }
                        if review.expected.get(&id).copied().flatten()
                            != reading_stats::left_at(&id)
                        {
                            desktop.errors.push(
                                "A desktop reading position changed during sync and was kept."
                                    .to_owned(),
                            );
                            continue;
                        }
                        let incoming = review
                            .proposal
                            .upload
                            .iter()
                            .find(|book| book.id == id)
                            .and_then(|book| book.place.clone());
                        if let Some(place) = incoming {
                            match self.revisions.accept(&id, place, offset) {
                                Ok(()) => desktop.places.push(id),
                                Err(error) => desktop.errors.push(error),
                            }
                        }
                    }
                    for id in &phone.places {
                        if plan
                            .download
                            .iter()
                            .any(|pick| pick.place && &pick.id == id)
                            && let Some(place) = self
                                .offered
                                .iter()
                                .find(|book| &book.id == id)
                                .and_then(|book| book.place.as_ref())
                        {
                            self.revisions.acknowledge(id, &place.revision);
                        }
                    }
                    if let Err(error) = self.revisions.save() {
                        desktop.errors.push(error);
                    }
                    if !analyse.is_empty() {
                        app.start_batch(analyse, None, BatchMode::Open, ctx);
                    }
                    if let Some(session) = &self.pairing {
                        let _ = session.applied.send(desktop.clone());
                    }
                    self.phase = Phase::Applying(desktop, phone);
                }
                Event::Done => {
                    let state = std::mem::replace(&mut self.phase, Phase::Draft);
                    if let Phase::Applying(desktop, phone) = state {
                        self.phase = Phase::Done(desktop, phone);
                    }
                    self.pairing = None;
                }
                Event::Error(error) => {
                    self.phase = Phase::Error(error);
                    self.pairing = None;
                }
            }
        }
    }

    pub fn show(&mut self, app: &mut App, ctx: &egui::Context) -> bool {
        self.poll(app, ctx);
        let mut close = false;
        let mut pair = false;
        let mut reset = false;
        let mut approve = false;
        let response = egui::Modal::new(egui::Id::unique("android-lan")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading("Sync with Android");
            ui.add_space(8.0);
            match &mut self.phase {
                Phase::Draft => {
                    if self.interfaces.is_empty() {
                        ui.label("Connect this computer to your local network to pair.");
                        if ui.button("Refresh network interfaces").clicked() {
                            self.interfaces = transport::addresses();
                            self.address = self.interfaces.first().map(|(_, ip)| *ip);
                        }
                    } else {
                        egui::ComboBox::from_id_salt("network")
                            .selected_text(self.address.map_or("Choose an interface".to_owned(), |ip| ip.to_string()))
                            .show_ui(ui, |ui| {
                                for (name, ip) in &self.interfaces {
                                    ui.selectable_value(&mut self.address, Some(*ip), format!("{name} · {ip}"));
                                }
                            });
                    }
                    ui.label("Select books to offer to your phone. You can also pair just to receive books.");
                    ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Find a book"));
                    let query = self.search.trim().to_lowercase();
                    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        for book in self.shelf.iter().filter(|b| query.is_empty() || b.title.to_lowercase().contains(&query)) {
                            let mut checked = self.chosen.contains(&book.id);
                            if ui.checkbox(&mut checked, &book.title).changed() {
                                if checked {
                                    self.chosen.insert(book.id.clone());
                                } else {
                                    self.chosen.remove(&book.id);
                                }
                            }
                        }
                    });
                    ui.checkbox(&mut self.share_files, "Book files");
                    ui.checkbox(&mut self.share_shelf, "Shelf metadata");
                    ui.checkbox(&mut self.share_places, "Reading positions");
                    ui.checkbox(&mut self.share_saved_items, "Saved passages, bookmarks and notes");
                    ui.checkbox(&mut self.share_options, "Per-book reading options");
                    ui.separator();
                    ui.label("Portable settings & activity");
                    ui.checkbox(&mut self.share_direction, "Reading direction");
                    ui.checkbox(&mut self.share_typography, "Typography and spacing");
                    ui.checkbox(&mut self.share_theme, "Active reader theme (stays local by default)");
                    ui.checkbox(&mut self.share_dict_order, "Dictionary list and order");
                    ui.checkbox(&mut self.share_dict_enabled, "Dictionary enablement (stays local by default)");
                    ui.checkbox(&mut self.share_vocabulary, "Vocabulary, levels and known words");
                    ui.checkbox(&mut self.share_sessions, "Reading sessions (idempotent totals)");
                    let any_book_data = self.share_files
                        || self.share_shelf
                        || self.share_places
                        || self.share_saved_items
                        || self.share_options;
                    let valid = self.address.is_some()
                        && self.chosen.len() <= lan::MAX_BOOKS
                        && (self.chosen.is_empty() || any_book_data);
                    pair = ui.add_enabled(valid, egui::Button::new("Show pairing code")).clicked();
                }
                Phase::Pairing => {
                    let session = self.pairing.as_ref().expect("pairing state has a session");
                    ui.label("Open Sync with desktop on your phone and scan this code.");
                    ui.vertical_centered(|ui| draw_qr(ui, &session.qr));
                    let left = session.expires.saturating_duration_since(Instant::now()).as_secs();
                    ui.weak(format!("Code expires in {left}s"));
                    if ui.button("Copy pairing code").clicked() {
                        ctx.copy_text(session.code.clone());
                    }
                    ctx.request_repaint_after(Duration::from_secs(1));
                }
                Phase::Connected => {
                    ui.spinner();
                    ui.label("Phone connected. Review the transfer on your phone.");
                }
                Phase::Review(review) => {
                    ui.strong("Review phone request");
                    egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                        if !review.selected.download.is_empty() {
                            ui.label("Send to phone");
                            for (pick, requested) in review.selected.download.iter_mut().zip(&review.proposal.download) {
                                let Some(book) = self.offered.iter().find(|b| b.id == pick.id) else { continue };
                                choice_row(ui, &book.title, pick, requested, None);
                            }
                        }
                        if review.proposal.download_settings.any() {
                            ui.label("Send reader settings to phone");
                            settings_row(
                                ui,
                                &mut review.selected.download_settings,
                                review.proposal.download_settings,
                                &self.offered_settings,
                            );
                        }
                        if review.proposal.download_sessions && self.offered_sessions_count > 0 {
                            ui.checkbox(
                                &mut review.selected.download_sessions,
                                format!("Send reading sessions to phone ({})", self.offered_sessions_count),
                            );
                        }
                        if !review.selected.upload.is_empty() {
                            ui.label("Receive from phone");
                            for (pick, book) in review.selected.upload.iter_mut().zip(&review.proposal.upload) {
                                let comparison = review.comparison.get(&book.id).copied();
                                let description = match comparison {
                                    Some(PlaceChange::Conflict) => book.place.as_ref().map(|place| {
                                        let current = review.expected[&book.id].map_or(0, |p| p.spine + 1);
                                        format!("Both devices moved. Desktop chapter {current}, phone chapter {}.", place.locator.spine + 1)
                                    }),
                                    Some(PlaceChange::Older) => Some("Desktop already has a newer position.".into()),
                                    _ => book.place.as_ref().and_then(|place| place.passage.as_ref())
                                        .filter(|passage| !passage.excerpt.is_empty())
                                        .map(|passage| format!("{} · {}", passage.chapter, passage.excerpt)),
                                };
                                let installed = self.shelf.iter().any(|local| local.id == book.id && local.path.is_file());
                                let can_place = book.place.is_some() && comparison != Some(PlaceChange::Older)
                                    && (book.bytes.is_some() || installed);
                                let available = Choice {
                                    id: book.id.clone(),
                                    file: book.bytes.is_some() && !installed,
                                    place: can_place,
                                    options: book.options.is_some() && (installed || book.bytes.is_some()),
                                    shelf: book.shelf.is_some() && (installed || book.bytes.is_some()),
                                    saved_items: book.saved_items.as_ref().is_some_and(|i| !i.is_empty()),
                                };
                                choice_row(ui, &book.title, pick, &available, description.as_deref());
                                if comparison == Some(PlaceChange::Conflict)
                                    && let Some(passage) = book.place.as_ref().and_then(|place| place.passage.as_ref())
                                {
                                    ui.weak(&passage.excerpt);
                                }
                                pick.place &= installed || pick.file;
                                pick.options &= installed || pick.file;
                                pick.shelf &= installed || pick.file;
                            }
                        }
                        if review.proposal.upload_settings.any() {
                            ui.label("Receive settings from phone");
                            let available = SettingsChoice {
                                direction: review.proposal.upload_settings.direction.is_some()
                                    && !review.selected.download_settings.direction,
                                typography: review.proposal.upload_settings.typography.is_some()
                                    && !review.selected.download_settings.typography,
                                theme: review.proposal.upload_settings.theme.is_some()
                                    && !review.selected.download_settings.theme,
                                dict_order: review.proposal.upload_settings.dictionaries.is_some()
                                    && !review.selected.download_settings.dict_order,
                                dict_enabled: review.proposal.upload_settings.dictionaries.is_some()
                                    && !review.selected.download_settings.dict_enabled,
                                vocabulary: review.proposal.upload_settings.vocabulary.is_some(),
                            };
                            review.selected.upload_settings.direction &= available.direction;
                            review.selected.upload_settings.typography &= available.typography;
                            review.selected.upload_settings.theme &= available.theme;
                            review.selected.upload_settings.dict_order &= available.dict_order;
                            review.selected.upload_settings.dict_enabled &= available.dict_enabled;
                            review.selected.upload_settings.vocabulary &= available.vocabulary;
                            settings_row(
                                ui,
                                &mut review.selected.upload_settings,
                                available,
                                &review.proposal.upload_settings,
                            );
                        }
                        if !review.proposal.upload_sessions.is_empty() {
                            ui.checkbox(
                                &mut review.selected.upload_sessions,
                                format!("Receive reading sessions from phone ({})", review.proposal.upload_sessions.len()),
                            );
                        }
                    });
                    let enabled = review.selected.download.iter().chain(&review.selected.upload).any(Choice::selected)
                        || review.selected.download_settings.any()
                        || review.selected.upload_settings.any()
                        || review.selected.download_sessions
                        || review.selected.upload_sessions;
                    approve = ui.add_enabled(enabled, egui::Button::new("Confirm sync")).clicked();
                }
                Phase::Transfer(_) | Phase::Applying(_, _) => {
                    ui.spinner();
                    ui.label("Syncing selected books and positions…");
                }
                Phase::Done(desktop, phone) => {
                    ui.strong("Sync finished");
                    ui.label(format!("Desktop received {} files and {} positions.", desktop.stored.len(), desktop.places.len()));
                    ui.label(format!("Phone received {} files and {} positions.", phone.stored.len(), phone.places.len()));
                    if !desktop.options.is_empty() || !phone.options.is_empty() {
                        ui.label(format!("Reading options updated for {} books across both devices.", desktop.options.len() + phone.options.len()));
                    }
                    if !desktop.shelf.is_empty() || !phone.shelf.is_empty() {
                        ui.label(format!("Shelf metadata updated for {} books across both devices.", desktop.shelf.len() + phone.shelf.len()));
                    }
                    if !desktop.saved_items.is_empty() || !phone.saved_items.is_empty() {
                        ui.label(format!("Saved passages & notes synced for {} books across both devices.", desktop.saved_items.len() + phone.saved_items.len()));
                    }
                    let settings_total = desktop.settings.count() + phone.settings.count();
                    if settings_total > 0 {
                        ui.label(format!("Portable settings synced ({settings_total} groups)."));
                    }
                    let sessions_total = desktop.sessions + phone.sessions;
                    if sessions_total > 0 {
                        ui.label(format!("Reading sessions synced ({sessions_total} records)."));
                    }
                    for error in desktop.errors.iter().chain(&phone.errors) {
                        ui.label(RichText::new(error).color(crate::palette::warn()));
                    }
                    reset = ui.button("Pair another phone").clicked();
                }
                Phase::Error(error) => {
                    ui.label(RichText::new(error.as_str()).color(crate::palette::warn()));
                    reset = ui.button("Back to pairing").clicked();
                }
            }
            ui.add_space(6.0);
            close = ui.button("Close").clicked();
        });
        if close || response.should_close() {
            return false;
        }
        if pair && let Err(error) = self.start(app, ctx) {
            self.phase = Phase::Error(error);
        }
        if reset {
            self.phase = Phase::Draft;
            self.pairing = None;
        }
        if approve && let Phase::Review(review) = std::mem::replace(&mut self.phase, Phase::Draft) {
            let mut plan = review.selected.clone();
            plan.download.retain(Choice::selected);
            plan.upload.retain(Choice::selected);
            if self
                .pairing
                .as_ref()
                .is_some_and(|session| session.review.send(plan).is_ok())
            {
                self.phase = Phase::Transfer(review);
            } else {
                self.phase = Phase::Error("The phone disconnected before confirmation.".into());
            }
        }
        true
    }
}

fn choice_row(
    ui: &mut egui::Ui,
    title: &str,
    choice: &mut Choice,
    available: &Choice,
    detail: Option<&str>,
) {
    ui.group(|ui| {
        ui.label(title);
        if let Some(detail) = detail {
            ui.weak(detail);
        }
        ui.horizontal_wrapped(|ui| {
            if available.file {
                ui.checkbox(&mut choice.file, "File");
            }
            if available.shelf {
                ui.checkbox(&mut choice.shelf, "Shelf metadata");
            }
            if available.place {
                ui.checkbox(&mut choice.place, "Reading position");
            }
            if available.options {
                ui.checkbox(&mut choice.options, "Reading options");
            }
            if available.saved_items {
                ui.checkbox(&mut choice.saved_items, "Saved passages & notes");
            }
        });
    });
}

fn export_dictionary_config() -> Option<DictionaryConfig> {
    let root = hanstat::dict::root();
    let rows = hanstat::dict::manage::list(&root);
    let mut ordered_titles = Vec::new();
    let mut enabled_titles = Vec::new();
    for (entry, meta) in rows {
        let Some(title) = meta
            .map(|m| m.title.trim().to_owned())
            .filter(|t| !t.is_empty() && t.len() <= 256 && !t.chars().any(char::is_control))
        else {
            continue;
        };
        if ordered_titles.len() >= lan::MAX_DICTIONARIES {
            break;
        }
        if entry.enabled {
            enabled_titles.push(title.clone());
        }
        ordered_titles.push(title);
    }
    (!ordered_titles.is_empty()).then_some(DictionaryConfig {
        ordered_titles,
        enabled_titles,
    })
}

fn apply_dictionary_config(
    config: &DictionaryConfig,
    apply_order: bool,
    apply_enabled: bool,
) -> Result<(), String> {
    let root = hanstat::dict::root();
    let title_by_id: HashMap<String, String> = hanstat::dict::manage::list(&root)
        .into_iter()
        .filter_map(|(entry, meta)| meta.map(|m| (entry.id, m.title)))
        .collect();
    let rank: HashMap<&str, usize> = config
        .ordered_titles
        .iter()
        .enumerate()
        .map(|(i, t)| (t.as_str(), i))
        .collect();
    let known: HashSet<&str> = config.ordered_titles.iter().map(String::as_str).collect();
    let enabled_set: HashSet<&str> = config.enabled_titles.iter().map(String::as_str).collect();
    hanstat::dict::manage::edit_manifest(&root, |manifest| {
        if apply_order {
            let mut indexed: Vec<(usize, _)> = manifest.dicts.drain(..).enumerate().collect();
            indexed.sort_by_key(|(orig, entry)| {
                let r = title_by_id
                    .get(&entry.id)
                    .and_then(|t| rank.get(t.as_str()).copied())
                    .unwrap_or(usize::MAX);
                (r, *orig)
            });
            manifest.dicts = indexed.into_iter().map(|(_, entry)| entry).collect();
        }
        if apply_enabled {
            for entry in &mut manifest.dicts {
                if let Some(title) = title_by_id.get(&entry.id)
                    && known.contains(title.as_str())
                {
                    entry.enabled = enabled_set.contains(title.as_str());
                }
            }
        }
    })
}

fn settings_row(
    ui: &mut egui::Ui,
    choice: &mut SettingsChoice,
    available: SettingsChoice,
    settings: &PortableSettings,
) {
    ui.group(|ui| {
        if available.direction
            && let Some(dir) = settings.direction
        {
            let label = format!(
                "Reading direction ({}, {})",
                if dir.vertical {
                    "Vertical"
                } else {
                    "Horizontal"
                },
                if dir.spread {
                    "Two-page spreads"
                } else {
                    "Single page"
                }
            );
            ui.checkbox(&mut choice.direction, label);
        }
        if available.typography
            && let Some(typo) = settings.typography
        {
            let label = format!(
                "Typography ({}, {} pt, {:.2}× lines)",
                if typo.sans_default {
                    "Sans serif"
                } else {
                    "Serif"
                },
                typo.font_size,
                typo.line_spacing_hundredths as f32 / 100.0
            );
            ui.checkbox(&mut choice.typography, label);
        }
        if available.theme
            && let Some(th) = &settings.theme
        {
            let label = format!("Active reader theme ({})", th.id);
            ui.checkbox(&mut choice.theme, label);
        }
        if let Some(dicts) = &settings.dictionaries {
            if available.dict_order {
                let label = format!("Dictionary list and order ({})", dicts.ordered_titles.len());
                ui.checkbox(&mut choice.dict_order, label);
            }
            if available.dict_enabled {
                ui.checkbox(
                    &mut choice.dict_enabled,
                    "Dictionary enablement (stays local by default)",
                );
            }
        }
        if available.vocabulary
            && let Some(vocab) = &settings.vocabulary
        {
            let count = vocab.marked_zh.len() + vocab.marked_ko.len() + vocab.lists.len();
            let label = if count > 0 {
                format!("Vocabulary & known words ({count} items)")
            } else {
                "Vocabulary & known words".to_owned()
            };
            ui.checkbox(&mut choice.vocabulary, label);
        }
    });
}

fn export_vocabulary_config(known: &hanstat::known::Settings) -> Option<lan::VocabularyConfig> {
    let mut lists = Vec::new();
    for list in &known.lists {
        lists.push(lan::VocabularyListSync {
            name: list.name.clone(),
            korean: false,
            words: list.words.clone(),
        });
    }
    for list in &known.korean.lists {
        lists.push(lan::VocabularyListSync {
            name: list.name.clone(),
            korean: true,
            words: list.words.clone(),
        });
    }
    lists.truncate(lan::MAX_VOCAB_LISTS);
    let cfg = lan::VocabularyConfig {
        hsk2025: known.levels.clone(),
        hsk2021: known.hsk2021.clone(),
        hsk2: known.hsk2.clone(),
        tocfl: known.tocfl.clone(),
        korean_levels: known.korean.levels.clone(),
        marked_zh: known.marked.clone(),
        unknown_zh: known.unknown.clone(),
        names_zh: Vec::new(),
        marked_ko: known.korean.marked.clone(),
        unknown_ko: known.korean.unknown.clone(),
        names_ko: known.korean.names.clone(),
        lists,
        read_books: known
            .read
            .iter()
            .map(|b| lan::ReadBookSync {
                id: b.id.clone(),
                korean: b.korean,
                title: b.title.clone(),
                read: b.read,
                percent: b.percent,
                min_count: b.min_count,
                words: b.words.clone(),
                no_words: b.no_words,
                started: b.started,
                finished: b.finished,
                han: b.han,
            })
            .collect(),
        taken_back_zh: known.taken_back.clone(),
        taken_back_ko: known.korean.taken_back.clone(),
        lookups: reading_stats::all_lookups()
            .into_iter()
            .take(lan::MAX_LOOKUPS)
            .map(|(korean, l)| lan::LookupSync {
                word: l.word,
                korean,
                count: l.count,
                first: l.first,
                last: l.last,
                book: l.book,
            })
            .collect(),
    };
    cfg.any().then_some(cfg)
}

fn merge_vocabulary_config(known: &mut hanstat::known::Settings, incoming: &lan::VocabularyConfig) {
    fn union_u8(dst: &mut Vec<u8>, src: &[u8]) {
        for &v in src {
            if !dst.contains(&v) {
                dst.push(v);
            }
        }
        dst.sort_unstable();
    }
    fn union_str(dst: &mut Vec<String>, src: &[String]) {
        let mut seen: std::collections::HashSet<String> = dst.iter().cloned().collect();
        for w in src {
            let t = w.trim();
            if !t.is_empty() && seen.insert(t.to_owned()) {
                dst.push(t.to_owned());
            }
        }
    }
    union_u8(&mut known.levels, &incoming.hsk2025);
    union_u8(&mut known.hsk2021, &incoming.hsk2021);
    union_u8(&mut known.hsk2, &incoming.hsk2);
    union_u8(&mut known.tocfl, &incoming.tocfl);
    union_u8(&mut known.korean.levels, &incoming.korean_levels);
    union_str(&mut known.unknown, &incoming.unknown_zh);
    union_str(&mut known.marked, &incoming.marked_zh);
    known.marked.retain(|w| !known.unknown.contains(w));
    union_str(&mut known.korean.unknown, &incoming.unknown_ko);
    union_str(&mut known.korean.marked, &incoming.marked_ko);
    known
        .korean
        .marked
        .retain(|w| !known.korean.unknown.contains(w));
    union_str(&mut known.korean.names, &incoming.names_ko);
    union_str(&mut known.taken_back, &incoming.taken_back_zh);
    union_str(&mut known.korean.taken_back, &incoming.taken_back_ko);
    let mut read: Vec<lan::ReadBookSync> = known
        .read
        .iter()
        .map(|b| lan::ReadBookSync {
            id: b.id.clone(),
            korean: b.korean,
            title: b.title.clone(),
            read: b.read,
            percent: b.percent,
            min_count: b.min_count,
            words: b.words.clone(),
            no_words: b.no_words,
            started: b.started,
            finished: b.finished,
            han: b.han,
        })
        .collect();
    if lan::ReadBookSync::merge(&mut read, &incoming.read_books) {
        // Order kept: books already here stay in place, new ones follow.
        let added: std::collections::HashMap<&str, usize> = known
            .read
            .iter()
            .map(|b| (b.id.as_str(), b.added))
            .collect();
        known.read = read
            .into_iter()
            .map(|b| hanstat::known::ReadBook {
                added: added.get(b.id.as_str()).copied().unwrap_or(0),
                id: b.id,
                korean: b.korean,
                title: b.title,
                read: b.read,
                percent: b.percent,
                min_count: b.min_count,
                words: b.words,
                no_words: b.no_words,
                started: b.started,
                finished: b.finished,
                han: b.han,
            })
            .collect();
    }
    for list in &incoming.lists {
        let target = if list.korean {
            &mut known.korean.lists
        } else {
            &mut known.lists
        };
        if let Some(existing) = target.iter_mut().find(|l| l.name == list.name) {
            union_str(&mut existing.words, &list.words);
        } else {
            target.push(hanstat::known::WordList {
                name: list.name.clone(),
                path: PathBuf::new(),
                words: list.words.clone(),
            });
        }
    }
}

fn draw_qr(ui: &mut egui::Ui, qr: &qrcodegen::QrCode) {
    let pixels = (qr.size() + 8) as f32;
    let scale = (310.0 / pixels).floor().max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(pixels * scale), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
    for row in 0..qr.size() {
        for col in 0..qr.size() {
            if qr.get_module(col, row) {
                let top =
                    rect.min + pos2((col + 4) as f32 * scale, (row + 4) as f32 * scale).to_vec2();
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(top, Vec2::splat(scale)),
                    0.0,
                    Color32::BLACK,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocabulary_merge_takes_read_books_and_taken_back() {
        let mut known = hanstat::known::Settings::default();
        known.read.push(hanstat::known::ReadBook {
            id: "ab".repeat(32),
            title: "雾渡".into(),
            read: 100,
            percent: 90,
            min_count: 10,
            words: vec!["渡船".into()],
            added: 7,
            started: Some(20_000),
            ..Default::default()
        });
        let incoming = lan::VocabularyConfig {
            read_books: vec![
                lan::ReadBookSync {
                    id: "ab".repeat(32),
                    title: "雾渡".into(),
                    read: 200,
                    percent: 80,
                    min_count: 10,
                    words: vec!["渡船".into(), "河堤".into()],
                    ..Default::default()
                },
                lan::ReadBookSync {
                    id: "cd".repeat(32),
                    korean: true,
                    title: "t".into(),
                    read: 50,
                    words: vec!["사람".into()],
                    ..Default::default()
                },
            ],
            taken_back_zh: vec!["河堤".into()],
            ..Default::default()
        };
        merge_vocabulary_config(&mut known, &incoming);
        assert_eq!(known.read.len(), 2);
        let first = &known.read[0];
        assert_eq!((first.read, first.percent, first.words.len()), (200, 80, 2));
        // The later mark had no dates: ours stay; so does our "added" count.
        assert_eq!((first.started, first.added), (Some(20_000), 7));
        assert!(known.read[1].korean);
        assert_eq!(known.taken_back, ["河堤"]);
        let again = known.clone();
        merge_vocabulary_config(&mut known, &incoming);
        assert_eq!(known, again);
        // What we export carries them back.
        let out = export_vocabulary_config(&known).unwrap();
        assert_eq!(out.read_books.len(), 2);
        assert_eq!(out.taken_back_zh, ["河堤"]);
    }
}
