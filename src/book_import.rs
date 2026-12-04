use crate::{
    App, BatchMode, book_series, chapter_lengths, file_name, file_stem, fmt_int, palette, plural,
    reading_stats,
};
use eframe::egui::{self, RichText};
use hanstat::settings::Settings;
use hanstat::{books, history};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// A book already in the Library whose title matches a file being opened.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ExistingBook {
    id: String,
    title: String,
    korean: bool,
    format: String,
    han_total: u64,
    analysed: u64,
    file_name: String,
}

/// A file being opened whose title matches one or more books already in the
/// Library (different file contents).
#[derive(Clone, Debug, PartialEq, Eq)]
struct TitleConflict {
    path: PathBuf,
    title: String,
    existing: Vec<ExistingBook>,
}

/// One file ready to be opened/analysed, optionally replacing Library book(s).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OpenFile {
    pub(super) path: PathBuf,
    pub(super) replace: Vec<String>,
}

/// Result of inspecting one file before opening.
#[derive(Clone, Debug, PartialEq, Eq)]
enum CheckedFile {
    Ready(PathBuf),
    Conflict(TitleConflict),
}

enum QueuedFile {
    Ready(OpenFile),
    Conflict(TitleConflict),
}

#[derive(Clone, Copy)]
enum ReplaceChoice {
    Replace,
    KeepBoth,
    Skip,
}

/// Files being checked for Library title matches, or waiting for the user's
/// replace/keep/skip decision in the dialog.
pub(super) struct PendingOpen {
    /// Background thread inspecting titles (and SHA-256 on title hits).
    checking: Option<Receiver<Vec<CheckedFile>>>,
    /// Items in the order they were opened/dropped; `None` entries were skipped.
    items: Vec<Option<QueuedFile>>,
    /// Index in `items` of the conflict currently shown in the dialog.
    current: Option<usize>,
    /// Total number of conflicts in this open operation.
    total_conflicts: usize,
    /// Number of conflicts already decided.
    decided_conflicts: usize,
    /// Checkbox: apply the chosen action to every remaining conflict.
    apply_all: bool,
}

impl PendingOpen {
    fn checking(rx: Receiver<Vec<CheckedFile>>) -> Self {
        Self {
            checking: Some(rx),
            items: Vec::new(),
            current: None,
            total_conflicts: 0,
            decided_conflicts: 0,
            apply_all: false,
        }
    }

    fn from_checked(checked: Vec<CheckedFile>) -> Self {
        let mut items = Vec::with_capacity(checked.len());
        let mut total_conflicts = 0;
        let mut current = None;
        for c in checked {
            match c {
                CheckedFile::Ready(path) => items.push(Some(QueuedFile::Ready(OpenFile {
                    path,
                    replace: Vec::new(),
                }))),
                CheckedFile::Conflict(conflict) => {
                    if current.is_none() {
                        current = Some(items.len());
                    }
                    total_conflicts += 1;
                    items.push(Some(QueuedFile::Conflict(conflict)));
                }
            }
        }
        Self {
            checking: None,
            items,
            current,
            total_conflicts,
            decided_conflicts: 0,
            apply_all: false,
        }
    }

    fn apply_choice(&mut self, choice: ReplaceChoice) -> Option<Vec<OpenFile>> {
        let idx = self.current?;
        let apply_all = self.apply_all;
        let resolve = |slot: &mut Option<QueuedFile>| {
            let Some(QueuedFile::Conflict(c)) = slot.take() else {
                return false;
            };
            *slot = match choice {
                ReplaceChoice::Replace => Some(QueuedFile::Ready(OpenFile {
                    path: c.path,
                    replace: c.existing.into_iter().map(|e| e.id).collect(),
                })),
                ReplaceChoice::KeepBoth => Some(QueuedFile::Ready(OpenFile {
                    path: c.path,
                    replace: Vec::new(),
                })),
                ReplaceChoice::Skip => None,
            };
            true
        };
        if resolve(&mut self.items[idx]) {
            self.decided_conflicts += 1;
        }
        if apply_all {
            for slot in &mut self.items[idx + 1..] {
                if matches!(slot, Some(QueuedFile::Conflict(_))) && resolve(slot) {
                    self.decided_conflicts += 1;
                }
            }
        }
        self.current = self.items[idx + 1..]
            .iter()
            .position(|slot| matches!(slot, Some(QueuedFile::Conflict(_))))
            .map(|off| idx + 1 + off);
        if self.current.is_some() {
            return None;
        }
        Some(
            self.items
                .drain(..)
                .filter_map(|slot| match slot {
                    Some(QueuedFile::Ready(f)) => Some(f),
                    _ => None,
                })
                .collect(),
        )
    }
}

impl App {
    pub(super) fn open_dialog(&mut self, ctx: &egui::Context) {
        if let Some(files) = rfd::FileDialog::new()
            .add_filter("E-books and text", &["epub", "txt", "text"])
            .add_filter("All files", &["*"])
            .pick_files()
        {
            self.open_files(files, ctx);
        }
    }

    /// Open `files`: check first whether any file shares a title with a
    /// different book already in the Library, prompting to replace it if so.
    /// Once confirmed, one file is opened as usual; of several, all but the
    /// last are analysed in the background and recorded in the History, then
    /// the last is opened, so the book shown is the last one analysed.
    pub(super) fn open_files(&mut self, files: Vec<PathBuf>, ctx: &egui::Context) {
        if files.is_empty() {
            return;
        }
        if self.pending_open.is_some() {
            self.toast = Some((
                "Finish answering the replace prompt first.".into(),
                ctx.input(|i| i.time) + 4.0,
            ));
            return;
        }
        if files.len() > 1
            && self
                .batch
                .as_ref()
                .is_some_and(|b| b.mode != BatchMode::Auto)
        {
            self.toast = Some((
                "Still analysing the books opened before: open these once it has finished.".into(),
                ctx.input(|i| i.time) + 4.0,
            ));
            return;
        }
        if self.history.all().next().is_none() {
            let ready = files
                .into_iter()
                .map(|path| OpenFile {
                    path,
                    replace: Vec::new(),
                })
                .collect();
            self.open_confirmed(ready, ctx);
            return;
        }
        let library: Vec<ExistingBook> = self
            .history
            .all()
            .map(|e| ExistingBook {
                id: e.id.clone(),
                title: e.title.clone(),
                korean: e.stats.language.is_korean(),
                format: e.stats.format.clone(),
                han_total: e.stats.han_total,
                analysed: e.analysed,
                file_name: file_name(&e.path),
            })
            .collect();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let settings = self.settings.clone();
        std::thread::spawn(move || {
            let checked = check_open_files(files, &library, &settings);
            let _ = tx.send(checked);
            ctx.request_repaint();
        });
        self.pending_open = Some(PendingOpen::checking(rx));
    }

    pub(super) fn poll_pending_open(&mut self, ctx: &egui::Context) {
        let checked = {
            let Some(p) = &mut self.pending_open else {
                return;
            };
            let Some(rx) = &p.checking else { return };
            match rx.try_recv() {
                Ok(checked) => Some(checked),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.pending_open = None;
                    return;
                }
            }
        };
        let Some(checked) = checked else { return };
        let pending = PendingOpen::from_checked(checked);
        if pending.current.is_none() {
            let ready = pending
                .items
                .into_iter()
                .filter_map(|slot| match slot {
                    Some(QueuedFile::Ready(f)) => Some(f),
                    _ => None,
                })
                .collect();
            self.pending_open = None;
            self.open_confirmed(ready, ctx);
        } else {
            self.pending_open = Some(pending);
        }
    }

    pub(super) fn replace_window_open(&self) -> bool {
        self.pending_open
            .as_ref()
            .is_some_and(|p| p.current.is_some())
    }

    /// Ask whether a file with the same title as a Library book should replace it.
    pub(super) fn replace_window(&mut self, ctx: &egui::Context) {
        let Some(p) = &mut self.pending_open else {
            return;
        };
        let Some(idx) = p.current else { return };
        let Some(QueuedFile::Conflict(conflict)) = p.items.get(idx).and_then(|s| s.as_ref()) else {
            return;
        };
        let conflict = conflict.clone();
        let total_conflicts = p.total_conflicts;
        let decided = p.decided_conflicts;
        let remaining = total_conflicts.saturating_sub(decided);
        let has_other_files = p
            .items
            .iter()
            .enumerate()
            .any(|(i, slot)| i != idx && slot.is_some());
        let mut open = true;
        let mut choice: Option<ReplaceChoice> = None;
        let bounds = palette::popup_bounds(ctx);
        let max_inner = palette::popup_max_inner(ctx, bounds);
        palette::popup_window(ctx, "Already in the Library")
            .id(egui::Id::unique("replace-book-dialog"))
            .collapsible(false)
            .open(&mut open)
            .default_width(440.0_f32.min(max_inner.x))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(bounds.center())
            .show(ctx, |ui| {
                if total_conflicts > 1 {
                    ui.weak(format!("Conflict {} of {}", fmt_int((decided + 1) as u64), fmt_int(total_conflicts as u64)));
                }
                let heading = if conflict.existing.len() > 1 {
                    format!("There are {} copies of “{}” in the Library. Replace them with this file?",
                        fmt_int(conflict.existing.len() as u64), conflict.title)
                } else {
                    format!(
                        "“{}” is already in the Library. Replace it with this file?",
                        conflict.title
                    )
                };
                ui.label(heading);
                ui.add_space(4.0);
                let now = history::now();
                for e in conflict.existing.iter().take(2) {
                    ui.label(
                        RichText::new(format!(
                            "In Library: {}, {}, added {}",
                            e.format,
                            plural(e.han_total, "character"),
                            history::age(e.analysed, now),
                        ))
                        .weak(),
                    )
                    .on_hover_text(&e.file_name);
                }
                if conflict.existing.len() > 2 {
                    ui.label(
                        RichText::new(format!(
                            "…and {} more in the Library",
                            conflict.existing.len() - 2
                        ))
                        .weak(),
                    );
                }
                ui.label(
                    RichText::new(format!("New file: {}", file_name(&conflict.path))).weak(),
                )
                .on_hover_text(conflict.path.display().to_string());
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Replacing updates the Library copy and statistics, while keeping your reading stats, \
                         where you left off, read status and custom columns.",
                    )
                    .weak()
                    .small(),
                );
                if remaining > 1 {
                    ui.add_space(4.0);
                    let others = remaining - 1;
                    ui.checkbox(
                        &mut p.apply_all,
                        format!(
                            "Do the same for the other {} matching {}",
                            others,
                            if others == 1 { "book" } else { "books" }
                        ),
                    );
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Replace").clicked() {
                        choice = Some(ReplaceChoice::Replace);
                    }
                    if ui.button("Keep both").clicked() {
                        choice = Some(ReplaceChoice::KeepBoth);
                    }
                    let (skip_label, tip) = if has_other_files {
                        ("Skip", "Skip this file and continue the batch. Close the dialog or press Esc to cancel the batch.")
                    } else {
                        ("Cancel", "Cancel opening this file")
                    };
                    if ui.button(skip_label).on_hover_text(tip).clicked() {
                        choice = Some(ReplaceChoice::Skip);
                    }
                });
            });
        if !open {
            self.pending_open = None;
            return;
        }
        if let Some(choice) = choice
            && let Some(ready) = p.apply_choice(choice)
        {
            self.pending_open = None;
            self.open_confirmed(ready, ctx);
        }
    }

    fn open_confirmed(&mut self, mut files: Vec<OpenFile>, ctx: &egui::Context) {
        let Some(last) = files.pop() else { return };
        if files.is_empty() {
            self.open_replacing(last.path, last.replace, ctx);
            return;
        }
        if self
            .batch
            .as_ref()
            .is_some_and(|b| b.mode != BatchMode::Auto)
        {
            self.toast = Some((
                "Still analysing the books opened before: open these once it has finished.".into(),
                ctx.input(|i| i.time) + 4.0,
            ));
            return;
        }
        let todo = files
            .into_iter()
            .map(|f| {
                let mut item = self.batch_item(file_name(&f.path), f.path, self.default_segmenter);
                item.replace = f.replace;
                item
            })
            .collect();
        self.home = false;
        self.start_batch(todo, Some(last), BatchMode::Open, ctx);
    }

    /// Replace Library book(s) `old_ids` with `new_id` (a newly analysed file of
    /// the same title): carry over the user's custom columns, reading stats,
    /// reader place, read mark and reading-path placement, and remove the old
    /// Library row(s) and their stored copies, covers and word data.
    pub(super) fn replace_library_books(
        &mut self,
        old_ids: &[String],
        new_id: &str,
        ctx: &egui::Context,
    ) {
        let old_ids: Vec<String> = old_ids
            .iter()
            .filter(|id| id.as_str() != new_id && self.history.find(id).is_some())
            .cloned()
            .collect();
        if old_ids.is_empty() {
            return;
        }
        let mut moved_cols = false;
        let mut cols_changed = false;
        for old in &old_ids {
            if !moved_cols && self.columns.cols.rekey(old, new_id) {
                moved_cols = true;
                cols_changed = true;
            } else if self.columns.cols.forget(old) {
                cols_changed = true;
            }
        }
        if cols_changed {
            self.columns.save();
        }
        if let Some(old) = old_ids.iter().find(|old| {
            reading_stats::with(|s| {
                s.books.contains_key(old.as_str()) || s.places.contains_key(old.as_str())
            })
        }) {
            reading_stats::rekey(old, new_id, |s| s);
            if let Err(e) = reading_stats::save() {
                self.set_error("reading stats", e);
            }
        }
        let old_set: HashSet<String> = old_ids.iter().cloned().collect();
        let new_s = new_id.to_owned();
        self.edit_known(ctx, move |k| {
            let mut moved = k.read.iter().any(|b| b.id == new_s);
            let mut changed = false;
            k.read.retain_mut(|b| {
                if !old_set.contains(&b.id) {
                    return true;
                }
                changed = true;
                if !moved {
                    b.id.clone_from(&new_s);
                    moved = true;
                    true
                } else {
                    false
                }
            });
            changed
        });
        let st = &mut self.plan.settings;
        let mut plan_changed = false;
        let rekey_vec = |ids: &mut Vec<String>, changed: &mut bool| {
            let mut seen_new = ids.iter().any(|id| id == new_id);
            ids.retain_mut(|id| {
                if !old_ids.iter().any(|o| o == id) {
                    return true;
                }
                *changed = true;
                if !seen_new {
                    *id = new_id.to_owned();
                    seen_new = true;
                    true
                } else {
                    false
                }
            });
        };
        rekey_vec(&mut st.left_out, &mut plan_changed);
        for manual in st.manual.values_mut() {
            rekey_vec(manual, &mut plan_changed);
        }
        if plan_changed && let Err(e) = st.save() {
            self.history_error = Some(e);
        }
        for old in &old_ids {
            self.finish_profile_for(old);
            if let Err(e) = self.history.remove(old) {
                self.history_error = Some(e);
            }
            self.covers.remove(old);
            self.home_view.forget(old);
            chapter_lengths::forget(old);
            book_series::forget(old);
            self.exists.set(self.history.profile(old), false);
        }
        self.home_view.forget(new_id);
        self.profiles_version += 1;
    }
}

/// Normalised key for comparing book titles (trimmed, NFC, case-folded).
fn title_key(title: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    title.trim().nfc().collect::<String>().to_lowercase()
}

/// Inspect `files` against the Library's existing entries. A file conflicts
/// when it exists on disk, its title matches an entry already in the Library,
/// and its SHA-256 is not already in the Library (i.e. it is a different file
/// with the same title).
fn check_open_files(
    files: Vec<PathBuf>,
    library: &[ExistingBook],
    settings: &Settings,
) -> Vec<CheckedFile> {
    let mut by_title: HashMap<String, Vec<usize>> = HashMap::new();
    let mut known_ids: HashSet<&str> = HashSet::with_capacity(library.len());
    for (i, e) in library.iter().enumerate() {
        known_ids.insert(e.id.as_str());
        let k = title_key(&e.title);
        if !k.is_empty() {
            by_title.entry(k).or_default().push(i);
        }
    }
    files
        .into_iter()
        .map(|path| {
            if !path.is_file() {
                return CheckedFile::Ready(path);
            }
            let title = books::title(&path).unwrap_or_else(|| file_stem(&path));
            let key = title_key(&title);
            let Some(matches) = (!key.is_empty()).then(|| by_title.get(&key)).flatten() else {
                return CheckedFile::Ready(path);
            };
            let id = history::file_id(&path).ok();
            if id.as_deref().is_some_and(|id| known_ids.contains(id)) {
                return CheckedFile::Ready(path);
            }
            let input = settings.inputs_for(&path, id.as_deref());
            let korean = input
                .load(&path, None)
                .map(|book| book.korean)
                .unwrap_or_else(|_| {
                    let from_package = std::fs::read(&path)
                        .ok()
                        .and_then(|bytes| hanstat::extract::epub::package(bytes).ok())
                        .is_some_and(|pkg| pkg.korean);
                    input.language.korean(from_package)
                });
            let existing: Vec<_> = matches
                .iter()
                .map(|&i| &library[i])
                .filter(|entry| entry.korean == korean)
                .cloned()
                .collect();
            if existing.is_empty() {
                return CheckedFile::Ready(path);
            }
            CheckedFile::Conflict(TitleConflict {
                path,
                title,
                existing,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_open_files_detects_title_conflicts_only_for_different_files() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("hanstat-replace-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let orig_txt = dir.join("三体.txt");
        std::fs::write(&orig_txt, "旧版本正文").unwrap();
        let orig_id = history::file_id(&orig_txt).unwrap();

        let updated_dir = dir.join("updated");
        std::fs::create_dir_all(&updated_dir).unwrap();
        let updated_txt = updated_dir.join("三体.txt");
        std::fs::write(&updated_txt, "新版本正文").unwrap();

        let new_txt = dir.join("流浪地球.txt");
        std::fs::write(&new_txt, "新书").unwrap();

        // An EPUB with a different filename whose <dc:title> matches "三体".
        let epub = dir.join("three-body-fixed.epub");
        {
            let f = std::fs::File::create(&epub).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("META-INF/container.xml", opts).unwrap();
            z.write_all(
                br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                    <rootfiles><rootfile full-path="content.opf"/></rootfiles>
                </container>"#,
            )
            .unwrap();
            z.start_file("content.opf", opts).unwrap();
            z.write_all(
                r#"<package><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
                    <dc:title>三体</dc:title>
                </metadata></package>"#
                    .as_bytes(),
            )
            .unwrap();
            z.finish().unwrap();
        }

        let missing = dir.join("missing.txt");

        let library = vec![ExistingBook {
            id: orig_id,
            title: "三体".into(),
            korean: false,
            format: "TXT".into(),
            han_total: 5,
            analysed: 100,
            file_name: "三体.txt".into(),
        }];

        let checked = check_open_files(
            vec![
                orig_txt.clone(),
                updated_txt.clone(),
                new_txt.clone(),
                epub.clone(),
                missing.clone(),
            ],
            &library,
            &Settings::default(),
        );

        // Identical file (same SHA-256): no conflict.
        assert_eq!(checked[0], CheckedFile::Ready(orig_txt));
        // Different TXT with the same title: conflict.
        assert!(matches!(
            &checked[1],
            CheckedFile::Conflict(c) if c.path == updated_txt && c.title == "三体" && c.existing.len() == 1
        ));
        // Different title: no conflict.
        assert_eq!(checked[2], CheckedFile::Ready(new_txt));
        // EPUB with different filename but matching metadata title: conflict.
        assert!(matches!(
            &checked[3],
            CheckedFile::Conflict(c) if c.path == epub && c.title == "三体" && c.existing.len() == 1
        ));
        // Non-existent path: falls through to normal open error.
        assert_eq!(checked[4], CheckedFile::Ready(missing));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_open_applies_choices_and_preserves_order() {
        let existing = |id: &str, title: &str| ExistingBook {
            id: id.into(),
            title: title.into(),
            korean: false,
            format: "EPUB".into(),
            han_total: 100,
            analysed: 1,
            file_name: format!("{title}.epub"),
        };
        let checked = vec![
            CheckedFile::Ready(PathBuf::from("a.epub")),
            CheckedFile::Conflict(TitleConflict {
                path: PathBuf::from("b.epub"),
                title: "B".into(),
                existing: vec![existing("old-b", "B")],
            }),
            CheckedFile::Ready(PathBuf::from("c.epub")),
            CheckedFile::Conflict(TitleConflict {
                path: PathBuf::from("d.epub"),
                title: "D".into(),
                existing: vec![existing("old-d1", "D"), existing("old-d2", "D")],
            }),
        ];

        // Individual decisions: Replace first, KeepBoth second.
        let mut p = PendingOpen::from_checked(checked.clone());
        assert_eq!(p.total_conflicts, 2);
        assert_eq!(p.current, Some(1));
        assert!(p.apply_choice(ReplaceChoice::Replace).is_none());
        assert_eq!(p.current, Some(3));
        let ready = p.apply_choice(ReplaceChoice::KeepBoth).unwrap();
        assert_eq!(
            ready,
            vec![
                OpenFile {
                    path: PathBuf::from("a.epub"),
                    replace: vec![]
                },
                OpenFile {
                    path: PathBuf::from("b.epub"),
                    replace: vec!["old-b".into()]
                },
                OpenFile {
                    path: PathBuf::from("c.epub"),
                    replace: vec![]
                },
                OpenFile {
                    path: PathBuf::from("d.epub"),
                    replace: vec![]
                },
            ]
        );

        // Apply-all Skip: keeps only non-conflicting files in original order.
        let mut p = PendingOpen::from_checked(checked.clone());
        p.apply_all = true;
        let ready = p.apply_choice(ReplaceChoice::Skip).unwrap();
        assert_eq!(
            ready,
            vec![
                OpenFile {
                    path: PathBuf::from("a.epub"),
                    replace: vec![]
                },
                OpenFile {
                    path: PathBuf::from("c.epub"),
                    replace: vec![]
                },
            ]
        );

        // Apply-all Replace: replaces every conflicting book with all matching ids.
        let mut p = PendingOpen::from_checked(checked);
        p.apply_all = true;
        let ready = p.apply_choice(ReplaceChoice::Replace).unwrap();
        assert_eq!(
            ready,
            vec![
                OpenFile {
                    path: PathBuf::from("a.epub"),
                    replace: vec![]
                },
                OpenFile {
                    path: PathBuf::from("b.epub"),
                    replace: vec!["old-b".into()]
                },
                OpenFile {
                    path: PathBuf::from("c.epub"),
                    replace: vec![]
                },
                OpenFile {
                    path: PathBuf::from("d.epub"),
                    replace: vec!["old-d1".into(), "old-d2".into()],
                },
            ]
        );
    }
}
