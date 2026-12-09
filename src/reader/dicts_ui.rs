//! Popup dictionary management and settings (in the Settings window ⚙):
//! imported Yomitan dictionaries (turn on and off, reorder, delete),
//! importing more (a file dialog or zips dropped on the window), their
//! updates, and the popup's settings (lookup key, frequency order, theme,
//! size, Anki cards).

use super::popup::{self, LookupKey, Popup, PopupSettings};
use super::theme;
use eframe::egui::{self, RichText, vec2};
use hanstat::dict::format::{CheckResult, Entry, Meta, VERSION};
use hanstat::dict::jobs::{Jobs, State, Task, check_updates};
use hanstat::dict::lookup::DictInfo;
use hanstat::dict::manage;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

/// Automatic update checks at most this often (seconds).
const CHECK_EVERY: u64 = 24 * 3600;

type Rows = Vec<(Entry, Option<Meta>)>;
type DeleteResult = (Result<(), String>, Rows, Option<String>);

pub struct Manager {
    root: PathBuf,
    rows: Rows,
    jobs: Jobs,
    repaint: Arc<dyn Fn() + Send + Sync>,
    /// Initial `manage::list` running off the UI thread: `(rows, last_auto_check)`.
    loading: Option<Receiver<(Rows, u64)>>,
    checking: Option<Receiver<usize>>,
    /// Dictionary currently being deleted off the UI thread: `(id, rx)`.
    deleting: Option<(String, Receiver<DeleteResult>)>,
    /// Deferred until initial `loading` finishes.
    want_default: bool,
    /// [`Manager::install_korean_default`], deferred the same way.
    want_ko_default: bool,
    pending_auto_check: Option<bool>,
    confirm_delete: Option<String>,
    /// What the last finished jobs said.
    notes: Vec<(bool, String)>,
    /// An update check has finished: its result is shown, worked out from
    /// the rows each frame (one line, current after updates install).
    checked: bool,
    /// Install the updates the running check finds.
    install_found: bool,
}

/// What the rows' last check results add up to: (none failed, text).
fn check_summary(rows: &Rows) -> (bool, String) {
    let results = || {
        rows.iter()
            .filter_map(|(e, _)| e.check.as_ref().map(|c| &c.result))
    };
    let n = results()
        .filter(|r| matches!(r, CheckResult::Available { .. }))
        .count();
    let failed = results()
        .filter(|r| matches!(r, CheckResult::Failed(_)))
        .count();
    let s = if n == 1 { "" } else { "s" };
    (
        failed == 0,
        match (n, failed) {
            (0, 0) => "Every dictionary is up to date.".into(),
            (0, f) => format!("No updates found; {f} could not be checked."),
            (n, 0) => format!("{n} update{s} available."),
            (n, f) => format!("{n} update{s} available; {f} could not be checked."),
        },
    )
}

/// The rows by language, each in the list's order: (heading, row indices).
/// With no Korean dictionary, one group without a heading (the list as it
/// always was). A dictionary is Korean by its `sourceLanguage`, or as the
/// lookup engine found it (one imported before that was kept).
fn language_groups(rows: &Rows, loaded: &[DictInfo]) -> Vec<(Option<&'static str>, Vec<usize>)> {
    let korean = |(e, m): &(Entry, Option<Meta>)| {
        m.as_ref().is_some_and(|m| m.is_korean()) || loaded.iter().any(|d| d.id == e.id && d.korean)
    };
    let (ko, zh): (Vec<usize>, Vec<usize>) = (0..rows.len()).partition(|&i| korean(&rows[i]));
    if ko.is_empty() {
        return vec![(None, zh)];
    }
    let mut out = Vec::new();
    if !zh.is_empty() {
        out.push((Some("Chinese"), zh));
    }
    out.push((Some("Korean"), ko));
    out
}

fn fmt_size(b: u64) -> String {
    if b >= 1 << 30 {
        format!("{:.1} GB", b as f64 / (1u64 << 30) as f64)
    } else {
        format!("{:.0} MB", (b as f64 / (1u64 << 20) as f64).max(0.1))
    }
}

/// Dictionary updates off, as app updates are, with `HANSTAT_NO_UPDATE`.
fn updates_off() -> bool {
    std::env::var_os("HANSTAT_NO_UPDATE").is_some()
}

impl Manager {
    pub fn new(ctx: &egui::Context, popup: &Popup) -> Manager {
        let root = hanstat::dict::root();
        let c = ctx.clone();
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(move || c.request_repaint());
        let jobs = Jobs::start(root.clone(), popup.unloader(), true, repaint.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let r = root.clone();
        let rep = repaint.clone();
        let _ = std::thread::Builder::new()
            .name("dict-list".into())
            .spawn(move || {
                let last = hanstat::dict::format::Manifest::load(&r).last_auto_check;
                let rows = manage::list(&r);
                let _ = tx.send((rows, last));
                rep();
            });
        Manager {
            rows: Vec::new(),
            root,
            jobs,
            repaint,
            loading: Some(rx),
            checking: None,
            deleting: None,
            want_default: false,
            want_ko_default: false,
            pending_auto_check: None,
            confirm_delete: None,
            notes: Vec::new(),
            checked: false,
            install_found: false,
        }
    }

    pub(super) fn refresh(&mut self) {
        self.rows = manage::list(&self.root);
    }

    /// What finished jobs said: (ok, text).
    #[cfg(test)]
    pub(super) fn notes(&self) -> &[(bool, String)] {
        &self.notes
    }

    /// The update check's line: (ok, text), once a check has finished.
    fn check_note(&self) -> Option<(bool, String)> {
        (self.checked && self.checking.is_none()).then(|| check_summary(&self.rows))
    }

    /// The dictionaries listed: (id, title).
    #[cfg(test)]
    pub(super) fn listed(&self) -> Vec<(String, String)> {
        self.rows
            .iter()
            .map(|(e, m)| {
                (
                    e.id.clone(),
                    m.as_ref().map_or(String::new(), |m| m.title.clone()),
                )
            })
            .collect()
    }

    /// Dictionaries with an update found by the last check.
    pub fn updates(&self) -> usize {
        self.rows
            .iter()
            .filter(|(e, _)| {
                matches!(
                    e.check.as_ref().map(|c| &c.result),
                    Some(CheckResult::Available { .. })
                )
            })
            .count()
    }

    /// An import, download or deletion running (or waiting).
    pub fn working(&self) -> bool {
        self.jobs.busy() || self.deleting.is_some()
    }

    pub fn busy(&self) -> bool {
        self.jobs.busy()
            || self.checking.is_some()
            || self.deleting.is_some()
            || self.loading.is_some()
    }

    /// Check for updates now (in the background); `install`: install what
    /// is found.
    pub fn check(&mut self, ctx: &egui::Context, install: bool) {
        if self.checking.is_some() || updates_off() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let root = self.root.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(check_updates(&root, true));
            c.request_repaint();
        });
        self.checking = Some(rx);
        self.install_found = install;
    }

    /// With no dictionary at all, CC-CEDICT is downloaded (once ever: a
    /// deleted one stays deleted).
    pub fn install_default(&mut self) {
        if updates_off() {
            return;
        }
        if self.loading.is_some() {
            self.want_default = true;
            return;
        }
        self.run_install_default();
    }

    fn run_install_default(&mut self) {
        if updates_off() || !self.rows.is_empty() {
            return;
        }
        let mut first = false;
        let _ = manage::edit_manifest(&self.root, |m| {
            first = m.dicts.is_empty() && !m.default_installed;
            m.default_installed = true;
        });
        if first {
            let (title, url) = hanstat::dict::jobs::DEFAULT;
            self.jobs.add(
                title.to_owned(),
                Task::Install {
                    url: url.to_owned(),
                },
            );
        }
    }

    /// With a Korean book open and no Korean dictionary, KRDICT KO-EN and
    /// the pronunciations are downloaded (once ever, as CC-CEDICT is).
    /// `has_korean`: a loaded dictionary is Korean (as the lookup engine
    /// tells, which also knows ones imported without `sourceLanguage`).
    pub fn install_korean_default(&mut self, has_korean: bool) {
        if updates_off() || has_korean {
            return;
        }
        if self.loading.is_some() {
            self.want_ko_default = true;
            return;
        }
        self.run_install_korean_default();
    }

    fn run_install_korean_default(&mut self) {
        if updates_off()
            || self
                .rows
                .iter()
                .any(|(_, m)| m.as_ref().is_some_and(|m| m.is_korean()))
        {
            return;
        }
        let mut first = false;
        let _ = manage::edit_manifest(&self.root, |m| {
            first = !m.ko_default_installed;
            m.ko_default_installed = true;
        });
        if first {
            for (title, url) in hanstat::dict::jobs::KO_DEFAULTS {
                self.jobs.add(
                    title.to_owned(),
                    Task::Install {
                        url: url.to_owned(),
                    },
                );
            }
        }
    }

    /// The daily check, on startup.
    pub fn auto_check(&mut self, ctx: &egui::Context, settings: &PopupSettings) {
        if !settings.check_updates || updates_off() {
            return;
        }
        if self.loading.is_some() {
            self.pending_auto_check = Some(settings.auto_install);
            return;
        }
        let last = hanstat::dict::format::Manifest::load(&self.root).last_auto_check;
        self.run_auto_check(ctx, last, settings.auto_install);
    }

    fn run_auto_check(&mut self, ctx: &egui::Context, last: u64, auto_install: bool) {
        if hanstat::dict::format::now().saturating_sub(last) >= CHECK_EVERY
            && self
                .rows
                .iter()
                .any(|(_, m)| m.as_ref().is_some_and(|m| m.update.is_some()))
        {
            self.check(ctx, auto_install);
        }
    }

    pub fn import(&mut self, zips: Vec<PathBuf>) {
        for z in zips {
            let label = z.file_name().map_or_else(
                || z.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            self.jobs.add(
                label,
                Task::Import {
                    zip: z,
                    replace: None,
                },
            );
        }
    }

    fn update(&mut self, id: &str) {
        let Some((e, m)) = self.rows.iter().find(|(e, _)| e.id == id) else {
            return;
        };
        let title = m.as_ref().map_or(id.to_owned(), |m| m.title.clone());
        let (url, revision) = match e.check.as_ref().map(|c| &c.result) {
            Some(CheckResult::Available {
                revision,
                download_url,
            }) => (download_url.clone(), revision.clone()),
            // Another version's files: the same revision downloaded again.
            _ => match m.as_ref().and_then(|m| m.update.clone()) {
                Some(u) => (u.download_url, String::new()),
                None => return,
            },
        };
        if self
            .jobs
            .list
            .iter()
            .any(|j| j.label == title && !matches!(j.state(), State::Done(_)))
        {
            return;
        }
        self.jobs.add(
            title,
            Task::Update {
                id: id.to_owned(),
                url,
                revision,
            },
        );
    }

    fn update_all(&mut self) {
        let ids: Vec<String> = self
            .rows
            .iter()
            .filter(|(e, _)| {
                matches!(
                    e.check.as_ref().map(|c| &c.result),
                    Some(CheckResult::Available { .. })
                )
            })
            .map(|(e, _)| e.id.clone())
            .collect();
        for id in ids {
            self.update(&id);
        }
    }

    /// Take in finished jobs, checks, initial load and deletions. Call every frame.
    pub fn poll(&mut self, ctx: &egui::Context, popup: &Popup) {
        if let Some(rx) = &self.loading
            && let Ok((rows, last)) = rx.try_recv()
        {
            self.loading = None;
            self.rows = rows;
            if std::mem::take(&mut self.want_default) {
                self.run_install_default();
            }
            if std::mem::take(&mut self.want_ko_default) {
                self.run_install_korean_default();
            }
            if let Some(auto_install) = self.pending_auto_check.take() {
                self.run_auto_check(ctx, last, auto_install);
            }
        }
        if let Some((_, rx)) = &self.deleting
            && let Ok((r, rows, freq_sort)) = rx.try_recv()
        {
            self.deleting = None;
            if let Err(e) = r {
                self.notes.push((false, e));
            }
            self.rows = rows;
            popup.reload(freq_sort);
        }
        let done = self.jobs.take_finished();
        if !done.is_empty() {
            for (label, r) in done {
                self.notes.push(match r {
                    Ok(m) => (true, m),
                    Err(e) => (false, format!("{label}: {e}")),
                });
            }
            self.refresh();
        }
        if let Some(rx) = &self.checking
            && let Ok(n) = rx.try_recv()
        {
            self.checking = None;
            self.checked = true;
            self.refresh();
            if self.install_found && n > 0 {
                self.update_all();
            }
        }
        if self.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    /// Change the list (on/off, order), then reload the popup's dictionaries.
    pub(super) fn edit(
        &mut self,
        popup: &Popup,
        settings: &PopupSettings,
        f: impl FnOnce(&mut hanstat::dict::format::Manifest),
    ) {
        let mut new_entries = None;
        if let Err(e) = manage::edit_manifest(&self.root, |m| {
            f(m);
            new_entries = Some(m.dicts.clone());
        }) {
            self.notes.push((false, e));
        }
        if let Some(entries) = new_entries {
            let mut metas: std::collections::HashMap<String, Option<Meta>> =
                self.rows.drain(..).map(|(e, m)| (e.id, m)).collect();
            self.rows = entries
                .into_iter()
                .map(|e| {
                    let m = metas
                        .remove(&e.id)
                        .unwrap_or_else(|| manage::read_meta(&self.root.join(&e.id)));
                    (e, m)
                })
                .collect();
        }
        popup.reload(settings.freq_sort.clone());
    }

    pub(super) fn delete(&mut self, id: &str, popup: &mut Popup, settings: &PopupSettings) {
        if self.deleting.is_some() {
            return;
        }
        popup.close();
        let id_owned = id.to_owned();
        let root = self.root.clone();
        let unloader = popup.unloader();
        let freq_sort = settings.freq_sort.clone();
        let repaint = self.repaint.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("dict-delete".into())
            .spawn(move || {
                let r = unloader
                    .unload(vec![id_owned.clone()])
                    .and_then(|_| manage::delete(&root, &id_owned));
                let rows = manage::list(&root);
                let _ = tx.send((r, rows, freq_sort));
                repaint();
            });
        self.deleting = Some((id.to_owned(), rx));
    }

    /// The Popup dictionary section inside the Settings window (⚙).
    /// Returns whether any popup setting changed.
    pub fn section_ui(
        &mut self,
        ui: &mut egui::Ui,
        popup: &mut Popup,
        settings: &mut PopupSettings,
        in_reader: bool,
    ) -> bool {
        let before = (
            settings.lookup_key,
            settings.freq_sort.clone(),
            settings.show_freq,
            settings.check_updates,
            settings.auto_install,
            settings.popup_size,
            settings.font_size,
            settings.popup_theme.clone(),
            settings.scan_delay_ms,
            settings.auto_hide,
            settings.hide_delay_ms,
            (
                settings.tone_colors,
                settings.tone_colors_word,
                settings.custom_tone_colors,
                settings.show_lookups,
                settings.show_counts,
            ),
        );
        let mut action: Option<Action> = None;
        let weak = ui.visuals().weak_text_color();
        let warn = ui.visuals().warn_fg_color;
        let err_color = ui.visuals().error_fg_color;

        ui.horizontal(|ui| {
            if ui
                .button("Import…")
                .on_hover_text("Yomitan dictionaries (.zip); you can also drop them on the window")
                .clicked()
            {
                action = Some(Action::Pick);
            }
            let can_check = !updates_off() && self.checking.is_none();
            let check = ui
                .add_enabled(
                    can_check,
                    egui::Button::new(if self.checking.is_some() {
                        "Checking…"
                    } else {
                        "Check for updates"
                    }),
                )
                .on_hover_text("Asks each dictionary's site for its latest revision")
                .on_disabled_hover_text(if updates_off() {
                    "HANSTAT_NO_UPDATE is set: updates are off."
                } else {
                    "Checking…"
                });
            if check.clicked() {
                action = Some(Action::Check);
            }
            let n = self.updates();
            if n > 1 && ui.button(format!("Update all ({n})")).clicked() {
                action = Some(Action::UpdateAll);
            }
        });
        ui.add_space(4.0);
        if self.rows.is_empty() {
            ui.label(
                RichText::new(
                    "No dictionaries yet. Import Yomitan dictionaries (.zip files): term dictionaries for the \
                     popup's definitions, frequency lists for its ranks.",
                )
                .color(weak),
            );
        }
        if !self.rows.is_empty() {
            egui::ScrollArea::horizontal()
                .id_salt("dict-rows-scroll")
                .show(ui, |ui| {
                    egui::Grid::new("dict-rows")
                        .num_columns(9)
                        .spacing([10.0, 6.0])
                        .striped(true)
                        .show(ui, |ui| {
                            let groups = language_groups(&self.rows, &popup.dicts);
                            let head = |ui: &mut egui::Ui, t: &str| {
                                ui.label(RichText::new(t).size(12.0).color(weak));
                            };
                            for t in [
                                "On",
                                "",
                                "Dictionary",
                                "Kind",
                                "Entries",
                                "Size",
                                "Updates",
                                "Collapsed",
                                "",
                            ] {
                                head(ui, t);
                            }
                            ui.end_row();
                            for (name, idx) in &groups {
                            if let Some(name) = name {
                                ui.label("");
                                ui.label("");
                                ui.label(RichText::new(*name).strong())
                                    .on_hover_text("Each language has its own dictionaries and order: Korean text is looked up in these only");
                                ui.end_row();
                            }
                            for (k, &i) in idx.iter().enumerate() {
                                let (e, m) = &self.rows[i];
                                let prev = k.checked_sub(1).map(|k| idx[k]);
                                let next = idx.get(k + 1).copied();
                                let mut on = e.enabled;
                                if ui
                                    .checkbox(&mut on, "")
                                    .on_hover_text("Use in the popup")
                                    .changed()
                                {
                                    action = Some(Action::Enable(e.id.clone(), on));
                                }
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            prev.is_some(),
                                            egui::Button::new(super::icons::glyph(
                                                ui.ctx(),
                                                super::icons::CARET_UP,
                                                false,
                                            ))
                                            .small(),
                                        )
                                        .on_hover_text("Earlier in the popup")
                                        .clicked()
                                        && let Some(j) = prev
                                    {
                                        action = Some(Action::Move(i, j));
                                    }
                                    if ui
                                        .add_enabled(
                                            next.is_some(),
                                            egui::Button::new(super::icons::glyph(
                                                ui.ctx(),
                                                super::icons::CARET_DOWN,
                                                false,
                                            ))
                                            .small(),
                                        )
                                        .on_hover_text("Later in the popup")
                                        .clicked()
                                        && let Some(j) = next
                                    {
                                        action = Some(Action::Move(i, j));
                                    }
                                });
                                match m {
                                    Some(m) => {
                                        let title = ui.label(RichText::new(&m.title).strong());
                                        let mut tip = format!("Revision {}", m.revision);
                                        for (k, v) in [
                                            ("By", &m.author),
                                            ("", &m.description),
                                            ("", &m.attribution),
                                        ] {
                                            if let Some(v) = v {
                                                tip.push_str(&format!(
                                                    "\n{}{v}",
                                                    if k.is_empty() {
                                                        String::new()
                                                    } else {
                                                        format!("{k}: ")
                                                    }
                                                ));
                                            }
                                        }
                                        title.on_hover_text(tip);
                                        ui.label(match (m.has_terms(), m.has_freq()) {
                                            _ if m.has_pron() => "Pronunciation",
                                            (true, true) => "Terms, frequency",
                                            (false, true) => "Frequency",
                                            _ => "Terms",
                                        });
                                        ui.label(crate::fmt_int(m.terms.max(m.freqs)));
                                        ui.label(fmt_size(m.bytes)).on_hover_text("On disk");
                                        // Update status.
                                        let busy_here = self.jobs.list.iter().find(|j| {
                                            j.label == m.title
                                                && !matches!(j.state(), State::Done(_))
                                        });
                                        if busy_here.is_some() {
                                            ui.label(RichText::new("Updating…").color(weak));
                                        } else if m.version != VERSION {
                                            if m.update.is_some() {
                                                if ui
                                                    .button("Import again")
                                                    .on_hover_text("Made by another version of 夜读: downloaded again from its site")
                                                    .clicked()
                                                {
                                                    action = Some(Action::Update(e.id.clone()));
                                                }
                                            } else {
                                                ui.label(
                                                    RichText::new("Import its zip again")
                                                        .color(warn),
                                                )
                                                .on_hover_text("Made by another version of 夜读");
                                            }
                                        } else {
                                            match e.check.as_ref().map(|c| &c.result) {
                                                Some(CheckResult::Available {
                                                    revision, ..
                                                }) => {
                                                    if ui
                                                        .button(format!("Update to {revision}"))
                                                        .on_hover_text(format!(
                                                            "Installed: {}",
                                                            m.revision
                                                        ))
                                                        .clicked()
                                                    {
                                                        action = Some(Action::Update(e.id.clone()));
                                                    }
                                                }
                                                Some(CheckResult::UpToDate) => {
                                                    ui.label(
                                                        RichText::new("Up to date").color(weak),
                                                    );
                                                }
                                                Some(CheckResult::Failed(err)) => {
                                                    ui.label(
                                                        RichText::new("Check failed").color(warn),
                                                    )
                                                    .on_hover_text(err);
                                                }
                                                None if m.update.is_none() => {
                                                    ui.label(
                                                        RichText::new("No updates").color(weak),
                                                    )
                                                    .on_hover_text(
                                                        "This dictionary doesn't say where updates are published",
                                                    );
                                                }
                                                None => {
                                                    ui.label("");
                                                }
                                            }
                                        }
                                    }
                                    None => {
                                        ui.label(RichText::new("Unreadable").color(warn));
                                        ui.label("");
                                        ui.label("");
                                        ui.label("");
                                        ui.label("");
                                    }
                                }
                                if m.as_ref().is_some_and(|m| m.has_terms()) {
                                    let mut c = e.collapsed;
                                    if ui
                                        .checkbox(&mut c, "")
                                        .on_hover_text("Its entries start collapsed in the popup (click its bar there to open them)")
                                        .changed()
                                    {
                                        action = Some(Action::Collapse(e.id.clone(), c));
                                    }
                                } else {
                                    ui.label("");
                                }
                                if self.deleting.as_ref().is_some_and(|(id, _)| id == &e.id) {
                                    ui.label(RichText::new("Deleting…").color(weak));
                                } else if self.confirm_delete.as_deref() == Some(&e.id) {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add_enabled(
                                                self.deleting.is_none(),
                                                egui::Button::new(
                                                    RichText::new("Delete").color(err_color),
                                                ),
                                            )
                                            .clicked()
                                        {
                                            action = Some(Action::Delete(e.id.clone()));
                                        }
                                        if ui.button("Keep").clicked() {
                                            action = Some(Action::KeepIt);
                                        }
                                    });
                                } else if ui
                                    .add_enabled(
                                        self.deleting.is_none(),
                                        egui::Button::new(super::icons::glyph(
                                            ui.ctx(),
                                            super::icons::TRASH,
                                            false,
                                        )),
                                    )
                                    .on_hover_text("Delete this dictionary")
                                    .clicked()
                                {
                                    action = Some(Action::AskDelete(e.id.clone()));
                                }
                                ui.end_row();
                            }
                            }
                        });
                    // Floating scroll bars cover the bottom of the content. Keep
                    // their full interaction height clear of the last row's controls.
                    ui.add_space(ui.spacing().scroll.bar_width);
                });
        }
        // Jobs.
        for j in &self.jobs.list {
            ui.horizontal(|ui| {
                let (text, frac) = match j.state() {
                    State::Waiting => ("waiting".to_owned(), 0.0),
                    State::Downloading { done, total } => (
                        format!(
                            "downloading {}",
                            total.map_or(fmt_size(done), |t| format!(
                                "{} of {}",
                                fmt_size(done),
                                fmt_size(t)
                            ))
                        ),
                        total.map_or(0.0, |t| done as f32 / t.max(1) as f32),
                    ),
                    State::Importing => ("importing".to_owned(), j.progress.fraction()),
                    State::Done(_) => ("done".to_owned(), 1.0),
                };
                ui.label(&j.label);
                ui.add(egui::ProgressBar::new(frac).desired_width(220.0).text(text));
                if ui.small_button("Cancel").clicked() {
                    j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            });
        }
        if let Some((ok, n)) = self.check_note() {
            ui.label(RichText::new(n).color(if ok { weak } else { err_color }));
        }
        for (ok, n) in self.notes.iter().rev().take(4) {
            ui.label(RichText::new(n).color(if *ok { weak } else { err_color }));
        }
        for e in &popup.errors {
            ui.label(RichText::new(e).color(err_color));
        }
        ui.add_space(6.0);
        egui::Grid::new("dict-settings")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Look up with");
                ui.horizontal_wrapped(|ui| {
                    for k in LookupKey::ALL {
                        ui.radio_value(&mut settings.lookup_key, k, k.label());
                    }
                })
                .response
                .on_hover_text(
                    "Hold it with the pointer on a word; press it again to close the popup (or, with no key, rest the pointer on it)",
                );
                ui.end_row();
                ui.label("Scan delay");
                ui.add_enabled(
                    settings.lookup_key == LookupKey::None,
                    egui::DragValue::new(&mut settings.scan_delay_ms)
                        .range(0..=2000)
                        .speed(5.0)
                        .suffix(" ms"),
                )
                .on_hover_text("With no key: how long the pointer rests on a word before it is looked up")
                .on_disabled_hover_text("For looking up with no key");
                ui.end_row();
                ui.label("");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut settings.auto_hide, "Auto-hide the popup")
                        .on_hover_text(
                            "Close the popup when the pointer, with the key held, moves off the text (not onto the popup)",
                        );
                    ui.add_enabled(
                        settings.auto_hide,
                        egui::DragValue::new(&mut settings.hide_delay_ms)
                            .range(0..=5000)
                            .speed(10.0)
                            .prefix("after ")
                            .suffix(" ms"),
                    )
                    .on_hover_text("How long the pointer stays off the text before the popup closes");
                });
                ui.end_row();
                let lists: Vec<(String, String)> = popup
                    .dicts
                    .iter()
                    .filter(|d| d.has_freq && !d.korean)
                    .map(|d| (d.id.clone(), d.title.clone()))
                    .collect();
                ui.label("Order by");
                let shown = settings
                    .freq_sort
                    .as_ref()
                    .and_then(|id| lists.iter().find(|(i, _)| i == id))
                    .map_or("Dictionary order".to_owned(), |(_, t)| format!("{t} ranks"));
                egui::ComboBox::from_id_salt("dict-freq-sort")
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut settings.freq_sort, None, "Dictionary order");
                        for (id, t) in &lists {
                            ui.selectable_value(
                                &mut settings.freq_sort,
                                Some(id.clone()),
                                format!("{t} ranks"),
                            );
                        }
                    })
                    .response
                    .on_hover_text("Choose which word or reading appears first when several entries match the same number of characters.");
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut settings.show_freq, "Show frequency ranks");
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut settings.tone_colors, "Colour pinyin by tone")
                    .on_hover_text("The headword's reading in the colours for tones 1–4 below.");
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut settings.tone_colors_word, "Colour the word by tone")
                    .on_hover_text("Each character of the headword in its syllable's tone colour, with or without the pinyin's.");
                ui.end_row();
                ui.label("Tone colours")
                    .on_hover_text("Colours for tones 1–4 in the popup. The neutral tone keeps the usual text colour.");
                ui.horizontal_wrapped(|ui| {
                    let theme = popup::popup_theme_for(ui.ctx(), &settings.popup_theme, in_reader);
                    let theme_tones = popup::Look::of(&theme).tones;
                    let defaults: popup::ToneColors = std::array::from_fn(|i| {
                        let c = theme_tones[i];
                        [c.r(), c.g(), c.b()]
                    });
                    let mut colors = settings.custom_tone_colors.unwrap_or(defaults);
                    let mut edited = false;
                    for (i, color) in colors.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label((i + 1).to_string());
                            edited |= ui
                                .color_edit_button_srgb(color)
                                .on_hover_text(format!("Tone {}", i + 1))
                                .changed();
                        });
                    }
                    if edited {
                        settings.custom_tone_colors = Some(colors);
                    }
                    if ui
                        .add_enabled(
                            settings.custom_tone_colors.is_some(),
                            egui::Button::new("Reset to default"),
                        )
                        .on_hover_text("Use the active popup theme's tone colours")
                        .clicked()
                    {
                        settings.custom_tone_colors = None;
                    }
                });
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut settings.show_counts, "Show how often the word occurs")
                    .on_hover_text("How many times this book and your Library use the word, under the headword.");
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut settings.show_lookups, "Show how often you looked it up")
                    .on_hover_text("\"Looked up N×\" under the headword. Lookups are still recorded for Vocabulary › Looked up.");
                ui.end_row();
                // Popup theme: match the active app/reader theme, or pick one of its own.
                ui.label("Popup theme");
                let fallback = popup::default_theme(ui.ctx(), in_reader);
                let current_th = (settings.popup_theme != popup::SAME_AS_PAGES)
                    .then(|| theme::find(ui.ctx(), &settings.popup_theme))
                    .flatten();
                let current_id = current_th.as_ref().map(|t| t.id.as_ref());
                let mut chosen: Option<String> = None;
                let button = ui
                    .add(
                        egui::Button::new(
                            current_th
                                .as_ref()
                                .map_or("Match app / reader", |t| t.name.as_ref()),
                        )
                        .right_text(super::icons::glyph(
                            ui.ctx(),
                            super::icons::CARET_DOWN,
                            false,
                        ))
                        .min_size(vec2(220.0, 0.0)),
                    )
                    .on_hover_text("The dictionary popup's colours");
                egui::Popup::menu(&button)
                    .id(egui::Id::unique("dict-popup-theme-list"))
                    .show(|ui| {
                        let max = crate::palette::dropdown_max_size(ui.ctx(), 72.0);
                        let w = 2.0 * theme::THEME_COLUMN + ui.spacing().item_spacing.x;
                        crate::palette::resizable_scroll_popup(
                            ui,
                            "dict-popup-theme-list-box",
                            vec2(w + 12.0, 490.0),
                            vec2(220.0, 140.0),
                            max,
                            |ui| {
                                let r = ui
                                    .allocate_ui(vec2(w, 30.0), |ui| {
                                        theme::swatch_as(
                                            ui,
                                            &fallback,
                                            "Match app / reader",
                                            current_th.is_none(),
                                        )
                                    })
                                    .inner;
                                if r.clicked() {
                                    chosen = Some(popup::SAME_AS_PAGES.to_owned());
                                    ui.close();
                                }
                                #[cfg(test)]
                                {
                                    let mut _items = Vec::new();
                                    if let Some(id) =
                                        theme::theme_columns(ui, current_id, &mut _items)
                                    {
                                        chosen = Some(id);
                                    }
                                }
                                #[cfg(not(test))]
                                if let Some(id) = theme::theme_columns(ui, current_id) {
                                    chosen = Some(id);
                                }
                            },
                        );
                    });
                if let Some(id) = chosen {
                    settings.popup_theme = id;
                }
                ui.end_row();
                ui.label("Popup font size");
                let is_auto = settings.font_size.is_none();
                let mut font_val = settings.font_size.unwrap_or(17.0).clamp(10.0, 36.0).round();
                ui.horizontal(|ui| {
                    let r = ui
                        .add(
                            egui::Slider::new(&mut font_val, 10.0..=36.0)
                                .step_by(1.0)
                                .custom_formatter(move |v, _| {
                                    if is_auto {
                                        "Auto".to_owned()
                                    } else {
                                        format!("{v:.0} pt")
                                    }
                                })
                                .custom_parser(|s| {
                                    s.trim()
                                        .strip_suffix("pt")
                                        .unwrap_or(s)
                                        .trim()
                                        .parse::<f64>()
                                        .ok()
                                }),
                        )
                        .on_hover_text(
                            "Font size inside the dictionary popup (Auto scales with the page / UI text size)",
                        );
                    if r.changed() {
                        settings.font_size = Some(font_val);
                    }
                    if ui
                        .add_enabled(settings.font_size.is_some(), egui::Button::new("Reset"))
                        .on_hover_text("Use automatic font size")
                        .clicked()
                    {
                        settings.font_size = None;
                    }
                });
                ui.end_row();
                ui.label("Popup size");
                ui.horizontal(|ui| {
                    ui.label(match settings.popup_size {
                        Some([w, h]) => format!("{w:.0} × {h:.0}"),
                        None => "Default".to_owned(),
                    })
                    .on_hover_text(
                        "Drag the popup's corner to resize it; longer entries scroll inside it (also with ↑ ↓)",
                    );
                    if ui
                        .add_enabled(settings.popup_size.is_some(), egui::Button::new("Reset"))
                        .clicked()
                    {
                        settings.popup_size = None;
                    }
                });
                ui.end_row();
                ui.label("Anki cards");
                ui.horizontal(|ui| {
                    if ui
                        .button("Set up…")
                        .on_hover_text(
                            "The deck, note type and fields of the notes the popup's + adds",
                        )
                        .clicked()
                    {
                        popup.cards.open_setup();
                    }
                    let c = &settings.anki;
                    ui.label(
                        RichText::new(if !c.enabled {
                            "Off".to_owned()
                        } else if !c.ready(false) && !c.ready(true) {
                            "Not set up".to_owned()
                        } else {
                            [(false, "Chinese"), (true, "Korean")]
                                .into_iter()
                                .filter(|&(korean, _)| c.ready(korean))
                                .map(|(korean, name)| {
                                    let p = c.profile(korean);
                                    format!("{name}: {} → {}", p.model, p.deck)
                                })
                                .collect::<Vec<_>>()
                                .join(" · ")
                        })
                        .color(weak),
                    );
                });
                ui.end_row();
                ui.label("Updates");
                ui.vertical(|ui| {
                    ui.add_enabled(
                        !updates_off(),
                        egui::Checkbox::new(&mut settings.check_updates, "Check once a day"),
                    );
                    ui.add_enabled(
                        !updates_off(),
                        egui::Checkbox::new(
                            &mut settings.auto_install,
                            "Install what is found without asking",
                        ),
                    );
                    ui.label(
                        RichText::new("Checks ask each dictionary's own site (most are on GitHub) for its latest revision.")
                            .size(12.0)
                            .color(weak),
                    );
                });
                ui.end_row();
            });
        match action {
            Some(Action::Pick) => {
                if let Some(files) = rfd::FileDialog::new()
                    .set_title("Import Yomitan dictionaries")
                    .add_filter("Yomitan dictionary", &["zip"])
                    .pick_files()
                {
                    self.import(files);
                }
            }
            Some(Action::Check) => self.check(ui.ctx(), false),
            Some(Action::UpdateAll) => self.update_all(),
            Some(Action::Update(id)) => self.update(&id),
            Some(Action::Enable(id, on)) => self.edit(popup, settings, |m| {
                if let Some(e) = m.dicts.iter_mut().find(|e| e.id == id) {
                    e.enabled = on;
                }
            }),
            Some(Action::Collapse(id, c)) => self.edit(popup, settings, |m| {
                if let Some(e) = m.dicts.iter_mut().find(|e| e.id == id) {
                    e.collapsed = c;
                }
            }),
            Some(Action::Move(a, b)) => self.edit(popup, settings, |m| {
                if a < m.dicts.len() && b < m.dicts.len() {
                    m.dicts.swap(a, b);
                }
            }),
            Some(Action::AskDelete(id)) => self.confirm_delete = Some(id),
            Some(Action::KeepIt) => self.confirm_delete = None,
            Some(Action::Delete(id)) => {
                self.confirm_delete = None;
                self.delete(&id, popup, settings);
            }
            None => {}
        }
        let after = (
            settings.lookup_key,
            settings.freq_sort.clone(),
            settings.show_freq,
            settings.check_updates,
            settings.auto_install,
            settings.popup_size,
            settings.font_size,
            settings.popup_theme.clone(),
            settings.scan_delay_ms,
            settings.auto_hide,
            settings.hide_delay_ms,
            (
                settings.tone_colors,
                settings.tone_colors_word,
                settings.custom_tone_colors,
                settings.show_lookups,
                settings.show_counts,
            ),
        );
        if after.1 != before.1 {
            popup.reload(settings.freq_sort.clone());
        }
        after != before
    }
}

enum Action {
    Pick,
    Check,
    UpdateAll,
    Update(String),
    Enable(String, bool),
    Collapse(String, bool),
    Move(usize, usize),
    AskDelete(String),
    KeepIt,
    Delete(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat::dict::format::Check;

    fn row(r: Option<CheckResult>) -> (Entry, Option<Meta>) {
        (
            Entry {
                id: "d".into(),
                enabled: true,
                check: r.map(|result| Check { result }),
                collapsed: false,
            },
            None,
        )
    }

    #[test]
    fn rows_are_grouped_by_language() {
        let mk = |id: &str, lang: Option<&str>| {
            let (mut e, _) = row(None);
            e.id = id.into();
            let m = Meta {
                source_language: lang.map(str::to_owned),
                ..Meta::default()
            };
            (e, Some(m))
        };
        // No Korean: the list as it was, no headings.
        let rows = vec![mk("a", None), mk("b", Some("zh"))];
        assert_eq!(language_groups(&rows, &[]), vec![(None, vec![0, 1])]);
        // Korean ones apart, in their order; one found Korean by the engine.
        let rows = vec![
            mk("k1", Some("ko")),
            mk("a", None),
            mk("old", None),
            mk("k2", Some("ko-KR")),
        ];
        let loaded = [DictInfo {
            id: "old".into(),
            title: String::new(),
            styles: String::new(),
            has_freq: false,
            korean: true,
            pron: false,
            dir: PathBuf::new(),
            collapsed: false,
        }];
        assert_eq!(
            language_groups(&rows, &loaded),
            vec![(Some("Chinese"), vec![1]), (Some("Korean"), vec![0, 2, 3])]
        );
    }

    /// One line from the rows: an installed update (its check cleared)
    /// turns "1 update available" into "up to date", with nothing stacked.
    #[test]
    fn check_summary_follows_rows() {
        let avail = || {
            Some(CheckResult::Available {
                revision: "2".into(),
                download_url: String::new(),
            })
        };
        let mut rows = vec![row(Some(CheckResult::UpToDate)), row(avail())];
        assert_eq!(check_summary(&rows), (true, "1 update available.".into()));
        rows[1] = row(None);
        assert_eq!(
            check_summary(&rows),
            (true, "Every dictionary is up to date.".into())
        );
        rows.push(row(Some(CheckResult::Failed("x".into()))));
        rows.push(row(avail()));
        rows.push(row(avail()));
        assert_eq!(
            check_summary(&rows),
            (false, "2 updates available; 1 could not be checked.".into())
        );
    }
}
