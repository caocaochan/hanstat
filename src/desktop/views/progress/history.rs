//! The parts of Data & privacy only this client can do: files, repairs that
//! take a while and what other devices get. The page itself is the core's.
use super::*;
use hanstat::progress_history as db;
use hanstat_progress::history::Result;
use serde_json::{Value, json};
use std::io::Write;

#[derive(Default)]
pub(super) struct Panel {
    note: String,
    job: Option<Arc<AtomicBool>>,
    repairing: bool,
}
impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            job.store(true, Ordering::Relaxed);
        }
    }
}
impl Panel {
    /// What the page says about work done here.
    pub(super) fn told(&self) -> Value {
        json!({"note":if self.repairing {""} else {&self.note},"repairing":self.repairing})
    }
    /// A new page starts without the outcome of the last action.
    pub(super) fn forget(&mut self) {
        if self.job.is_none() {
            self.note.clear()
        }
    }
}
/// What other devices get, for the page of sources.
pub(super) fn shared() -> Value {
    let c = crate::sync_backend::load_dropbox_config();
    let day = (c.last_sync_unix > 0).then(|| {
        let hour = hanstat::reading_stats::with(|s| s.settings.day_start_hour);
        hanstat::reading_stats::local_day(c.last_sync_unix as f64, hour)
    });
    json!({"on":c.connected,"chosen":c.prefs.progress,"sent":c.prefs.progress_mask(),"last":day})
}
fn export(lang: &str, path: &std::path::Path) -> Result<()> {
    // Publish only after every page is safely on disk.
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing destination")?)?;
    let mut command = json!({"op":"inspect","lang":lang});
    loop {
        let response = db::request(command.clone())?;
        if response["done"] == true {
            break;
        }
        tmp.write_all(
            response["lines"]
                .as_str()
                .ok_or("Invalid export page")?
                .as_bytes(),
        )?;
        command["cursor"] = response["cursor"].clone();
        command["through"] = response["through"].clone();
    }
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
fn execute(lang: &str, op: &str, cancel: &AtomicBool) -> Result<String> {
    if op != "export" {
        db::retry();
    }
    db::flush();
    let mut note = String::new();
    match op {
        "export" => {
            let ask = || {
                rfd::FileDialog::new()
                    .set_file_name(format!("hanstat-history-{lang}.jsonl"))
                    .add_filter("JSON Lines", &["jsonl"])
                    .save_file()
            };
            if let Some(path) = super::ask_file(ask).flatten() {
                export(lang, &path)?;
                note = "History exported.".into()
            }
        }
        "rebuild" => {
            note = loop {
                if cancel.load(Ordering::Relaxed) {
                    break "Repair paused. Resume it when you like.".into();
                }
                if db::request(json!({"op":"rebuild","lang":lang}))?["more"] != true {
                    break "Summaries rebuilt.".into();
                }
            }
        }
        _ => note = "Everything recorded so far is counted.".into(),
    }
    Ok(db::error().unwrap_or(note))
}
pub(super) fn start(app: &mut YeduApp, op: &str, cx: &mut Context<YeduApp>) {
    let lang = app.progress.lang.tag();
    let h = &mut app.progress.history;
    if op == "stop" {
        if let Some(job) = &h.job {
            job.store(true, Ordering::Relaxed)
        }
        return;
    }
    if h.job.is_some() {
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    h.job = Some(cancel.clone());
    h.repairing = op == "rebuild";
    h.note = if op == "export" {
        "Exporting history…".into()
    } else {
        String::new()
    };
    let op = op.to_owned();
    if h.repairing || op == "export" {
        vocabulary::refresh(app, cx)
    }
    cx.spawn(async move |this, cx| {
        let abort = cancel.clone();
        let result = cx
            .background_executor()
            .spawn(async move { execute(lang, &op, &abort) })
            .await;
        let _ = this.update(cx, |app, cx| {
            let h = &mut app.progress.history;
            if !h.job.as_ref().is_some_and(|id| Arc::ptr_eq(id, &cancel)) {
                return;
            }
            h.job = None;
            h.repairing = false;
            h.note = result.unwrap_or_else(|e| e.to_string());
            vocabulary::refresh(app, cx)
        });
    })
    .detach();
}
