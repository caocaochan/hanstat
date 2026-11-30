//! Main-window controls for portable book audio.
use crate::{App, reader::hbook};
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};

enum Done {
    Exported(PathBuf, usize),
    Imported(PathBuf, hbook::Imported),
}

#[derive(Default)]
pub(crate) struct Transfer {
    pub include_book: bool,
    job: Option<(&'static str, Receiver<Result<Done, String>>)>,
}

impl Transfer {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn status(&self) -> Option<&'static str> {
        self.job.as_ref().map(|(label, _)| *label)
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        label: &'static str,
        task: impl FnOnce() -> Result<Done, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(task());
            ctx.request_repaint();
        });
        self.job = Some((label, rx));
    }
}

fn dialog(title: &str) -> rfd::FileDialog {
    rfd::FileDialog::new()
        .set_title(title)
        .add_filter("Hanstat book audio", &["hbook"])
}

impl App {
    pub(crate) fn choose_book_export(
        &mut self,
        book: PathBuf,
        traditional: bool,
        ctx: &egui::Context,
    ) {
        let Some(mut dest) = dialog("Export book audio")
            .set_file_name(format!("{}.hbook", crate::file_stem(&book)))
            .save_file()
        else {
            return;
        };
        let has_extension = dest
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("hbook"));
        let named = has_extension || crate::portal::single_file(&dest);
        let replace = named && dest.is_file();
        if !named {
            dest.as_mut_os_string().push(".hbook");
        }
        let include = self.transfer.include_book;
        let id = self.report_id.clone();
        self.clear_error("book audio");
        self.transfer.start(ctx, "Exporting book audio…", move || {
            let count = hbook::export(&book, id, traditional, include, &dest, replace)
                .map_err(|e| e.to_string())?;
            Ok(Done::Exported(dest, count))
        });
    }

    pub(crate) fn choose_book_import(&mut self, ctx: &egui::Context) {
        if let Some(bundle) = dialog("Import book audio").pick_file() {
            self.start_book_import(bundle, None, ctx);
        }
    }

    fn start_book_import(&mut self, bundle: PathBuf, book: Option<PathBuf>, ctx: &egui::Context) {
        let library = self
            .history
            .entries
            .iter()
            .map(|e| (e.id.clone(), e.path.clone()))
            .collect();
        let books = self.history.books();
        self.clear_error("book audio");
        self.transfer.start(ctx, "Importing book audio…", move || {
            let result = hbook::import(&bundle, &books, &library, book.as_deref())
                .map_err(|e| e.to_string())?;
            Ok(Done::Imported(bundle, result))
        });
    }

    pub(crate) fn poll_book_transfer(&mut self, ctx: &egui::Context) {
        if self.pending_open.is_some() {
            return;
        }
        let Some((_, rx)) = &self.transfer.job else {
            return;
        };
        let done = match rx.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("The book audio transfer stopped unexpectedly.".into())
            }
        };
        self.transfer.job = None;
        let message = match done {
            Err(e) => {
                self.set_error("book audio", e);
                return;
            }
            Ok(Done::Exported(path, count)) => format!(
                "Saved {} to {}",
                crate::plural(count as u64, "recording"),
                crate::portal::shown(&path)
            ),
            Ok(Done::Imported(bundle, hbook::Imported::NeedBook(filename))) => {
                if let Some(book) = rfd::FileDialog::new()
                    .set_title(format!("Audio-only package — locate {filename}"))
                    .add_filter("Matching book", &["epub", "txt"])
                    .pick_file()
                {
                    self.start_book_import(bundle, Some(book), ctx);
                }
                return;
            }
            Ok(Done::Imported(
                _,
                hbook::Imported::Ready {
                    path,
                    count,
                    in_library,
                },
            )) => {
                let title = crate::file_stem(&path);
                if !in_library {
                    self.open_files(vec![path], ctx);
                }
                format!(
                    "Imported {} for {title}",
                    crate::plural(count as u64, "recording")
                )
            }
        };
        self.toast = Some((message, ctx.input(|i| i.time) + 7.0));
    }
}
