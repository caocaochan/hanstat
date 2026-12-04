//! 두루책방 catalogue. Editions are pinned to the original, attributed files.

use crate::{App, BatchMode};
use eframe::egui;
use hanstat::anki::BookCoverage;
use hanstat::extract::InputOptions;
use hanstat::profile::Profile;
use hanstat::segment::SegmenterKind;
use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

const ROOT: &str = "http://xn--hu1b40go5ck8x.com";
const PUBLISHER: &str = "https://see-art.org/두루책방/";

pub(crate) struct Edition {
    pub tier: u8,
    id: u16,
    file: &'static str,
    bytes: u64,
    hash: &'static str,
    pub title: &'static str,
    pub credits: &'static str,
}

static EDITIONS: LazyLock<Vec<Edition>> = LazyLock::new(|| {
    include_str!("../data/Duru-catalogue.tsv")
        .lines()
        .map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            Edition {
                tier: fields[0].parse().unwrap(),
                id: fields[1].parse().unwrap(),
                file: fields[2],
                bytes: fields[3].parse().unwrap(),
                hash: fields[4],
                title: fields[5],
                credits: fields[6],
            }
        })
        .collect()
});

pub(crate) fn by_hash(id: &str) -> Option<&'static Edition> {
    EDITIONS.iter().find(|e| e.hash == id)
}

impl Edition {
    pub fn source(&self) -> String {
        format!("{ROOT}/e-book/ecatalog5.php?Dir={}&catimage=1", self.id)
    }

    fn download(&self, http: &ureq::Agent, dir: &Path) -> Result<PathBuf, String> {
        let dest = dir.join(self.file);
        if hanstat::history::file_id(&dest).is_ok_and(|hash| hash == self.hash) {
            return Ok(dest);
        }
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let url = format!(
            "{ROOT}/e-book/download.php?kd=down2&cimg=1&sdir=1&fn={}",
            self.file
        );
        let mut response = http.get(&url).call().map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        let n = std::io::copy(
            &mut response.body_mut().as_reader().take(self.bytes + 1),
            &mut tmp,
        )
        .map_err(|e| e.to_string())?;
        tmp.flush().map_err(|e| e.to_string())?;
        if n != self.bytes
            || !hanstat::history::file_id(tmp.path()).is_ok_and(|hash| hash == self.hash)
        {
            return Err("File differs from the verified publisher edition".into());
        }
        tmp.persist(&dest).map_err(|e| e.to_string())?;
        Ok(dest)
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub open: bool,
    tier: Option<u8>,
    selected: BTreeSet<u16>,
    profiles: HashMap<u16, Profile>,
    job: Option<Job>,
    errors: Vec<String>,
}

struct Job {
    rx: Receiver<Message>,
    stop: Arc<AtomicBool>,
    import: bool,
    files: Vec<PathBuf>,
    done: usize,
    total: usize,
}

enum Message {
    Edition(Result<(u16, PathBuf, Option<Profile>), String>),
    Finished,
}

impl App {
    fn start_duru(&mut self, ctx: &egui::Context, import: bool) {
        let editions: Vec<_> = EDITIONS
            .iter()
            .filter(|e| self.duru.selected.contains(&e.id))
            .collect();
        let total = editions.len();
        let cache_dir = hanstat::models::cache_dir().join("duru");
        let analysis_cache = self.cache.clone();
        let names = self.known.settings.korean.names.clone();
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        self.duru.errors.clear();
        self.duru.job = Some(Job {
            rx,
            stop,
            import,
            files: Vec::new(),
            done: 0,
            total,
        });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let http = ureq::Agent::config_builder()
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(45)))
                .build()
                .new_agent();
            for edition in editions {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let result = edition
                    .download(&http, &cache_dir)
                    .and_then(|path| {
                        let profile = if import {
                            None
                        } else {
                            let analysed = hanstat::profile::analyse_file_ext(
                                &path,
                                InputOptions::default(),
                                SegmenterKind::Auto,
                                None,
                                &[],
                                &names,
                                &[],
                                Default::default(),
                                analysis_cache.as_ref(),
                                false,
                                &cancel,
                            )?;
                            Some(Profile::from_report(
                                edition.hash,
                                &analysed.report,
                                &analysed.names,
                            ))
                        };
                        Ok((edition.id, path, profile))
                    })
                    .map_err(|e| format!("{} · {e}", edition.title));
                if tx.send(Message::Edition(result)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            let _ = tx.send(Message::Finished);
            ctx.request_repaint();
        });
    }

    pub(crate) fn poll_duru(&mut self, ctx: &egui::Context) {
        let Some(job) = &mut self.duru.job else {
            return;
        };
        loop {
            match job.rx.try_recv() {
                Ok(Message::Edition(result)) => {
                    job.done += 1;
                    match result {
                        Ok((id, _, Some(profile))) => {
                            self.duru.profiles.insert(id, profile);
                        }
                        Ok((_, path, None)) => job.files.push(path),
                        Err(e) if !job.stop.load(Ordering::Relaxed) => self.duru.errors.push(e),
                        Err(_) => {}
                    }
                }
                Ok(Message::Finished) | Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) => return,
            }
        }
        let job = self.duru.job.take().unwrap();
        if job.import && !job.files.is_empty() {
            let files = job
                .files
                .into_iter()
                .map(|path| self.batch_item(crate::file_name(&path), path, self.default_segmenter))
                .collect();
            self.start_batch(files, None, BatchMode::Open, ctx);
        }
    }

    pub(crate) fn duru_window(&mut self, ctx: &egui::Context) {
        let mut open = self.duru.open;
        if !open {
            return;
        }
        let mut run = None;
        crate::palette::popup_window(ctx, "두루책방 · Korean graded books")
            .open(&mut open)
            .default_width(670.0)
            .show(ctx, |ui| {
                ui.hyperlink_to(
                    "Enuma and the Foundation SeeArt for Book Culture",
                    PUBLISHER,
                );
                let mut tier = self.duru.tier.unwrap_or(1);
                ui.horizontal_wrapped(|ui| {
                    for level in 1..=6 {
                        ui.selectable_value(&mut tier, level, format!("Level {level}"));
                    }
                });
                self.duru.tier = Some(tier);
                let visible = || EDITIONS.iter().filter(|e| e.tier == tier);
                let busy = self.duru.job.is_some() || self.batch.is_some() || self.job.is_some();
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Select level").clicked() {
                        self.duru.selected.extend(visible().map(|e| e.id));
                    }
                    if ui.button("Clear selection").clicked() {
                        self.duru.selected.clear();
                    }
                    let ready = !busy && !self.duru.selected.is_empty();
                    if ui
                        .add_enabled(ready, egui::Button::new("Estimate coverage"))
                        .clicked()
                    {
                        run = Some(false);
                    }
                    if ui
                        .add_enabled(ready, egui::Button::new("Add and analyse"))
                        .clicked()
                    {
                        run = Some(true);
                    }
                    ui.label(format!("{} selected", self.duru.selected.len()));
                });
                if let Some(job) = &self.duru.job {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!("{} of {}", job.done, job.total));
                        if ui.button("Stop").clicked() {
                            job.stop.store(true, Ordering::Relaxed);
                        }
                    });
                }
                for e in &self.duru.errors {
                    ui.colored_label(crate::palette::error(), e);
                }
                egui::ScrollArea::vertical()
                    .max_height(480.0)
                    .show(ui, |ui| {
                        for edition in visible() {
                            ui.horizontal(|ui| {
                                let mut checked = self.duru.selected.contains(&edition.id);
                                if ui.checkbox(&mut checked, "").changed() {
                                    if checked {
                                        self.duru.selected.insert(edition.id);
                                    } else {
                                        self.duru.selected.remove(&edition.id);
                                    }
                                }
                                ui.hyperlink_to(edition.title, edition.source())
                                    .on_hover_text(edition.credits);
                                let entry = self.history.find(edition.hash);
                                let saved = entry
                                    .and_then(|e| e.stats.known.as_ref())
                                    .map(|k| k.running_words);
                                let estimated = self
                                    .duru
                                    .profiles
                                    .get(&edition.id)
                                    .zip(self.known.korean_merged.as_deref())
                                    .map(|(p, k)| {
                                        BookCoverage::compute(
                                            k,
                                            p.chars.as_deref().unwrap_or_default(),
                                            &p.words,
                                            &p.names.iter().cloned().collect(),
                                            self.settings.skip_hapax,
                                        )
                                        .running_words
                                        .percent()
                                    });
                                if let Some(percent) = estimated.or(saved) {
                                    ui.weak(format!("{percent:.1}% known"));
                                }
                                if entry.is_some() {
                                    ui.weak("In Library");
                                }
                            });
                        }
                    });
            });
        self.duru.open = open;
        if let Some(import) = run {
            self.start_duru(ctx, import);
        }
    }
}
