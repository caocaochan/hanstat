//! Importing and updating dictionaries.

use super::*;

impl YeduApp {
    pub fn import_yomitan_dialog(&mut self, collection: bool, cx: &mut Context<Self>) {
        if self.dict_importing || self.dict_checking_updates || !self.dict_updating_ids.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new();
            let dialog = if collection {
                dialog.add_filter("Yomitan Dictionary Collection (.json)", &["json"])
            } else {
                dialog.add_filter("Yomitan Dictionary (.zip)", &["zip"])
            };
            if let Some(handle) = dialog.pick_file().await {
                let _ = this.update(cx, |app, cx| {
                    app.import_yomitan_bg(handle.path().to_path_buf(), collection, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn import_yomitan_bg(
        &mut self,
        path: std::path::PathBuf,
        collection: bool,
        cx: &mut Context<Self>,
    ) {
        if self.dict_importing
            || self.dict_checking_updates
            || !self.dict_updating_ids.is_empty()
            || self.data_dir_moving.is_some()
        {
            self.push_toast(
                "Wait for the current operation to finish before importing",
                cx,
            );
            return;
        }
        self.dict_importing = true;
        let start = if collection {
            "Reading Yomitan dictionary collection…"
        } else {
            "Importing Yomitan dictionary…"
        };
        self.dict_update_status = Some(start.to_owned());
        self.push_toast(start, cx);
        let freq_sort = self.dict_engine.config.freq_sort.clone();
        cx.spawn(async move |this, cx| {
            let (tx, rx) = async_channel::unbounded();
            let worker = cx.background_executor().spawn(async move {
                let res = if collection {
                    hanstat::dict::import::collection::import(
                        &hanstat::dict::root(),
                        &path,
                        |msg| {
                            let _ = tx.try_send(msg);
                        },
                    )
                } else {
                    import_yomitan_zip_blocking(&path)
                };
                let loaded = res
                    .is_ok()
                    .then(|| crate::dict_popup::load_dict_engine_blocking(freq_sort.as_deref()));
                (res, loaded)
            });
            while let Ok(msg) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    app.dict_update_status = Some(msg);
                    cx.notify();
                });
            }
            let (res, loaded) = worker.await;
            let _ = this.update(cx, |app, cx| {
                app.dict_importing = false;
                if let Some(loaded) = loaded {
                    app.dict_engine.install_loaded(loaded);
                    app.notify_dict_popup(cx);
                }
                let msg = res.unwrap_or_else(|e| format!("Import failed: {e}"));
                app.dict_update_status = Some(msg.clone());
                app.push_toast(msg, cx);
            });
        })
        .detach();
    }

    /// Manually download & install a starter Yomitan dictionary from Settings → Dictionary
    /// or the Setup Wizard. (Dictionaries are never downloaded automatically.)
    pub fn install_starter_dict_bg(
        &mut self,
        title: &'static str,
        url: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.dict_importing || self.dict_checking_updates || !self.dict_updating_ids.is_empty() {
            return;
        }
        self.dict_importing = true;
        let msg = format!("Downloading {title}…");
        self.dict_update_status = Some(msg.clone());
        self.push_toast(msg, cx);
        cx.notify();

        let shared_inner = self.dict_engine.shared_inner();
        let freq_sort = self.dict_engine.config.freq_sort.clone();
        cx.spawn(async move |this, cx| {
            let (res, loaded) = cx
                .background_executor()
                .spawn(async move {
                    crate::dict_popup::install_dict_blocking(
                        &shared_inner,
                        title,
                        url,
                        freq_sort.as_deref(),
                        |_| {},
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dict_importing = false;
                if let Some(loaded) = loaded {
                    app.dict_engine.install_loaded(loaded);
                    app.notify_dict_popup(cx);
                }
                match res {
                    Ok(msg) => {
                        app.dict_update_status = Some(msg.clone());
                        app.push_toast(msg, cx);
                    }
                    Err(e) => {
                        let msg = format!("{title}: download failed ({e})");
                        app.dict_update_status = Some(msg.clone());
                        app.push_toast(msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn check_dict_updates_bg(&mut self, cx: &mut Context<Self>) {
        if self.dict_importing || self.dict_checking_updates || !self.dict_updating_ids.is_empty() {
            return;
        }
        let dicts = self.dict_engine.list_dicts_meta();
        let updatable = dicts.iter().filter(|d| d.has_update_url).count();
        if updatable == 0 {
            let msg = "None of your installed dictionaries publish an update URL.".to_owned();
            self.dict_update_status = Some(msg.clone());
            self.push_toast(msg, cx);
            return;
        }
        self.dict_checking_updates = true;
        self.dict_update_status = Some(format!(
            "Checking {updatable} {} for updates…",
            if updatable == 1 {
                "dictionary"
            } else {
                "dictionaries"
            }
        ));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let available = cx
                .background_executor()
                .spawn(
                    async move { hanstat::dict::jobs::check_updates(&hanstat::dict::root(), true) },
                )
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dict_checking_updates = false;
                app.dict_engine.refresh_meta_rows();
                let rows = app.dict_engine.list_dicts_meta();
                let failed = rows
                    .iter()
                    .filter(|d| {
                        matches!(
                            d.update_check,
                            Some(hanstat::dict::format::CheckResult::Failed(_))
                        )
                    })
                    .count();
                let msg = if available > 0 && failed > 0 {
                    format!(
                        "{available} dictionary {} available ({failed} failed)",
                        if available == 1 { "update" } else { "updates" }
                    )
                } else if available > 0 {
                    format!(
                        "{available} dictionary {} available",
                        if available == 1 { "update" } else { "updates" }
                    )
                } else if failed > 0 {
                    format!(
                        "Update check failed for {failed} {}",
                        if failed == 1 {
                            "dictionary"
                        } else {
                            "dictionaries"
                        }
                    )
                } else {
                    format!(
                        "All {updatable} updatable {} are up to date",
                        if updatable == 1 {
                            "dictionary"
                        } else {
                            "dictionaries"
                        }
                    )
                };
                app.dict_update_status = Some(msg.clone());
                app.push_toast(msg, cx);
            });
        })
        .detach();
    }

    /// Download and install one or more dictionary updates sequentially off the UI thread.
    /// Each tuple is `(id, title, download_url, expected_revision)`.
    pub fn update_dicts_bg(
        &mut self,
        items: Vec<(String, String, String, String)>,
        cx: &mut Context<Self>,
    ) {
        if self.dict_importing || self.dict_checking_updates {
            return;
        }
        let queued: Vec<(String, String, String, String)> = items
            .into_iter()
            .filter(|(id, _, url, _)| !url.is_empty() && !self.dict_updating_ids.contains(id))
            .collect();
        if queued.is_empty() {
            return;
        }
        for (id, _, _, _) in &queued {
            self.dict_updating_ids.insert(id.clone());
        }
        let total = queued.len();
        self.dict_update_status = Some(format!("Updating {}…", queued[0].1));
        cx.notify();

        let shared_inner = self.dict_engine.shared_inner();
        let freq_sort = self.dict_engine.config.freq_sort.clone();
        cx.spawn(async move |this, cx| {
            let mut ok_count = 0usize;
            let mut last_msg = String::new();
            let mut errors: Vec<String> = Vec::new();
            for (id, title, url, rev) in queued {
                let status_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(format!(
                    "Downloading {title}…"
                ))));
                let done_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let status_poll = std::sync::Arc::clone(&status_slot);
                let done_poll = std::sync::Arc::clone(&done_flag);
                let this_poll = this.clone();
                let poller = cx.spawn(async move |cx| {
                    while !done_poll.load(std::sync::atomic::Ordering::Relaxed) {
                        let next = status_poll.lock().ok().and_then(|mut s| s.take());
                        if let Some(msg) = next {
                            let _ = this_poll.update(cx, |app, cx| {
                                app.dict_update_status = Some(msg);
                                cx.notify();
                            });
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(160))
                            .await;
                    }
                });

                let inner_c = std::sync::Arc::clone(&shared_inner);
                let id_c = id.clone();
                let title_c = title.clone();
                let freq_c = freq_sort.clone();
                let status_cb = std::sync::Arc::clone(&status_slot);
                let (res, reloaded) = cx
                    .background_executor()
                    .spawn(async move {
                        crate::dict_popup::update_dict_blocking(
                            &inner_c,
                            &id_c,
                            &title_c,
                            &url,
                            &rev,
                            freq_c.as_deref(),
                            move |s| {
                                if let Ok(mut slot) = status_cb.lock() {
                                    *slot = Some(s);
                                }
                            },
                        )
                    })
                    .await;
                done_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                drop(poller);

                let _ = this.update(cx, |app, cx| {
                    app.dict_updating_ids.remove(&id);
                    if let Some(loaded) = reloaded {
                        app.dict_engine.install_loaded(loaded);
                        app.notify_dict_popup(cx);
                    }
                    match res {
                        Ok(msg) => {
                            ok_count += 1;
                            last_msg = msg.clone();
                            app.dict_update_status = Some(msg);
                        }
                        Err(e) => {
                            let emsg = format!("{title}: {e}");
                            errors.push(emsg.clone());
                            app.dict_update_status = Some(format!("Update failed — {emsg}"));
                        }
                    }
                    cx.notify();
                });
            }
            let _ = this.update(cx, |app, cx| {
                let summary = if errors.is_empty() {
                    if total == 1 {
                        last_msg
                    } else {
                        format!("Updated {ok_count} dictionaries")
                    }
                } else if ok_count > 0 {
                    format!(
                        "Updated {ok_count} of {total} dictionaries ({} failed)",
                        errors.len()
                    )
                } else {
                    format!("Update failed: {}", errors[0])
                };
                app.dict_update_status = Some(summary.clone());
                app.push_toast(summary, cx);
            });
        })
        .detach();
    }
}
