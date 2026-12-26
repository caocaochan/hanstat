//! The Library: recounting, importing, reading dates, sorting.

use super::*;

impl YeduApp {
    pub fn trigger_library_recompute(&mut self, cx: &mut Context<Self>) {
        self.lib_stats_gen = self.lib_stats_gen.wrapping_add(1);
        let run_gen = self.lib_stats_gen;
        self.lib_stats_loading = true;
        let known_rev = self.known_rev;
        self.load_missing_covers_async(cx);

        let lang = self.library_lang;
        let entries = self.store.history.rows(lang).to_vec();
        let settings = self.store.settings.clone();
        let known_settings = self.store.known.clone();
        let left_out = self.store.left_out.clone();
        let marked_read: HashSet<String> = self
            .store
            .books
            .iter()
            .filter(|b| b.marked_read)
            .map(|b| b.id.clone())
            .collect();
        let plan_settings = self.plan_settings.clone();

        let all_books_for_counts: Vec<(String, Lang)> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.lang))
            .collect();

        cx.spawn(async move |this, cx| {
            let known_for_reader = known_settings.clone();
            let (stats, plan, know, counts, fresh_names) = cx
                .background_executor()
                .spawn(async move {
                    let (stats, plan, active_k, active_counts) = compute_library_stats_and_plan(
                        entries,
                        lang,
                        settings,
                        known_settings,
                        left_out,
                        marked_read,
                        plan_settings,
                    );
                    let hist_path = hanstat::history::History::path();
                    let mut know: PerLang<Option<Arc<hanstat::anki::Knowledge>>> =
                        PerLang::default();
                    let mut counts: PerLang<Option<Arc<crate::dict_popup::WordCounts>>> =
                        PerLang::default();
                    // The other languages' knowledge and counts, for books
                    // opened from outside this Library list.
                    for other in Lang::ALL.into_iter().filter(|&l| l != lang) {
                        let paths: Vec<std::path::PathBuf> = all_books_for_counts
                            .iter()
                            .filter(|(_, l)| *l == other)
                            .map(|(id, _)| hanstat::profile::path_in(&hist_path, id))
                            .collect();
                        let (k, c) = if paths.is_empty() {
                            (
                                Arc::new(hanstat::anki::Knowledge::empty(other.is_zh())),
                                crate::dict_popup::WordCounts::default(),
                            )
                        } else {
                            let (k, _) = crate::stats_engine::load_combined_knowledge(
                                &known_for_reader,
                                other,
                            );
                            (k, crate::dict_popup::WordCounts::of_profiles(&paths))
                        };
                        know[other] = Some(k);
                        counts[other] = Some(Arc::new(c));
                    }
                    know[lang] = Some(active_k);
                    counts[lang] = Some(Arc::new(active_counts));
                    let names: HashSet<String> = hanstat::load_user_dict().0.into_iter().collect();
                    (stats, plan, know, counts, names)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.lib_stats_gen == run_gen {
                    app.store.known_words_total = stats.knowledge_summary.total_words;
                    app.lib_vocab_stats = Some(stats);
                    app.computed_plan = Some(plan);
                    // A word marked meanwhile isn't in it; its own recompute
                    // is on the way.
                    for (l, k) in Lang::ALL.into_iter().zip(know.0) {
                        if app.known_rev == known_rev || app.reader_knowledge[l].is_none() {
                            app.reader_knowledge[l] = k;
                        }
                    }
                    app.lib_word_counts = counts;
                    app.user_names = fresh_names;
                    crate::reader_state::invalidate_word_mark_cache();
                    app.lib_stats_loading = false;
                    crate::views::progress::vocabulary::path_ready(app, cx);
                    app.start_auto_refresh_if_needed(cx);
                    if !app.style_auto_started
                        && app.store.settings.writing_style
                        && hanstat::style::download_size() == 0
                    {
                        app.style_auto_started = true;
                        app.start_style_rating_bg_inner(true, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn trigger_book_analysis(&mut self, cx: &mut Context<Self>) {
        self.analyse_import(None, cx);
    }

    pub(super) fn analyse_import(&mut self, replace: Option<String>, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            return;
        };
        self.book_analysis_gen = self.book_analysis_gen.wrapping_add(1);
        let run_gen = self.book_analysis_gen;
        self.book_analyzing = true;
        self.full_analysis = None;
        let known_rev = self.known_rev;

        let id = open.id;
        let path = open.path;
        let saved_sections = self
            .store
            .history
            .find(&id)
            .and_then(|e| e.sections.clone());
        let seg_kind = self.default_segmenter;
        let settings = self.store.settings.clone();
        let known_settings = self.store.known.clone();

        let had_cover = self.store.covers.contains_key(&id);
        cx.spawn(async move |this, cx| {
            let orig_id = id.clone();
            let orig_id_bg = orig_id.clone();
            let orig_path = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let large_existed = hanstat::history::large_cover_path(&id).is_file();
                    let res = analyze_book_full(
                        Some(id),
                        &path,
                        saved_sections,
                        seg_kind,
                        &settings,
                        &known_settings,
                    );
                    res.map(|(full, entry)| {
                        let need_reload = !had_cover
                            || full.id != orig_id_bg
                            || (!large_existed
                                && hanstat::history::large_cover_path(&full.id).is_file());
                        let cover = need_reload
                            .then(|| crate::store::load_cover_from_disk(&full.id))
                            .flatten();
                        (full, entry, cover)
                    })
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.book_analysis_gen == run_gen {
                    app.book_analyzing = false;
                    match result {
                        Ok((full, entry, cover)) => {
                            let canonical_id = full.id.clone();
                            let canonical_path = full.path.clone();
                            if let Some(ob) = &mut app.store.open_book
                                && (ob.id == orig_id || ob.path == orig_path)
                            {
                                ob.id = canonical_id.clone();
                                ob.path = canonical_path;
                            }
                            let was_absent = app.store.history.find(&canonical_id).is_none();
                            if replace.is_some()
                                && (canonical_id != orig_id
                                    || !hanstat::books::is_own_in(
                                        &hanstat::models::app_dir(),
                                        &full.path,
                                    ))
                            {
                                app.push_toast(
                                    "Could not verify the new Library copy. Original kept.",
                                    cx,
                                );
                                return;
                            }
                            if let Err(e) = app.store.history.record(entry, false) {
                                app.push_toast(e, cx);
                                return;
                            }
                            if let Some(old) = replace
                                && old != canonical_id
                            {
                                app.replace_edition(&old, &canonical_id, cx);
                            }
                            if was_absent {
                                record_manual_book_addition(&canonical_id);
                            }
                            if let Some(asset) = cover {
                                app.store.covers.insert(canonical_id.clone(), asset);
                            }
                            if orig_id != canonical_id && app.store.history.find(&orig_id).is_none()
                            {
                                app.store.covers.remove(&orig_id);
                            }
                            app.store.rebuild_books_from_history();
                            let mut wc = crate::dict_popup::WordCounts::default();
                            let pairs: Vec<(String, u32)> = full
                                .report
                                .word_freq
                                .iter()
                                .map(|(w, n)| (w.clone(), *n))
                                .collect();
                            wc.add(&pairs);
                            app.book_word_counts = Some(std::sync::Arc::new(wc));
                            let detected_id = full.id.clone();
                            app.full_analysis = Some(full);
                            app.auto_detect_library_series(Some(&detected_id), cx);
                            app.trigger_library_recompute(cx);
                            if app.known_rev != known_rev {
                                // Words were marked while it ran.
                                app.schedule_vocab_recompute(true, cx);
                            }
                        }
                        Err(e) => {
                            app.push_toast(format!("Analysis failed: {e}"), cx);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Check every book in the Library against the current analysis & coverage
    /// fingerprint (`HANSTAT_LIBRARY_FINGERPRINT`, `HANSTAT_COVERAGE_FINGERPRINT`,
    /// user dict, Anki/known words, and analysis settings) and silently queue
    /// any stale books for background re-analysis — matching pre-GPUI behavior.
    /// Each language's knowledge: the reader's, else loaded now.
    pub(super) fn lang_knowledge(&self) -> PerLang<Arc<hanstat::anki::Knowledge>> {
        PerLang::from_fn(|l| {
            self.reader_knowledge[l].clone().unwrap_or_else(|| {
                crate::stats_engine::load_combined_knowledge(&self.store.known, l).0
            })
        })
    }

    /// Each language's analysis and coverage inputs.
    pub(super) fn lang_digests(&self) -> PerLang<InputsDigest> {
        let know = self.lang_knowledge();
        PerLang::from_fn(|l| {
            lang_inputs_digest(l, &self.store.settings, &self.store.known, &know[l])
        })
    }

    pub fn start_auto_refresh_if_needed(&mut self, cx: &mut Context<Self>) {
        if self.reader_knowledge.iter().any(|(_, k)| k.is_none()) {
            return;
        }
        if self.batch_cancel.is_some() {
            return;
        }
        let digests = self.lang_digests();
        let combined_key = digests
            .iter()
            .map(|(_, d)| d.joined())
            .collect::<Vec<_>>()
            .join("|");
        if self.auto_refresh_done_key.as_deref() == Some(combined_key.as_str()) {
            return;
        }
        self.auto_refresh_done_key = Some(combined_key);

        let hist_path = hanstat::history::History::path();
        let books_dir = hanstat::books::dir_in(&hist_path);
        let mut jobs: Vec<BatchJob> = Vec::new();
        for e in self.store.history.all() {
            let d = &digests[e.stats.language.lang()];
            let joined = d.joined();
            let has_profile = self.store.history.profile(&e.id).is_file();
            let has_positions = self.store.history.positions(&e.id).is_file();
            let book_exists = hanstat::books::stored(&books_dir, &e.id)
                .unwrap_or_else(|| e.path.clone())
                .is_file();
            let needs_full = !has_profile
                || !has_positions
                || InputsDigest::analysis_of(&e.inputs) != Some(d.analysis.as_str());
            if needs_full && book_exists {
                jobs.push(BatchJob::Full {
                    entry: e.clone(),
                    inputs_joined: joined,
                });
            } else if has_profile && e.inputs != joined {
                jobs.push(BatchJob::CoverageOnly {
                    entry: e.clone(),
                    inputs_joined: joined,
                });
            }
        }
        if !jobs.is_empty() {
            self.run_batch_jobs("Updating the Library", jobs, cx);
        }
    }

    /// Manually re-analyse selected Library books, or all books in the active
    /// language tab when `ids` is `None`.
    pub fn start_reanalyse_books(&mut self, ids: Option<HashSet<String>>, cx: &mut Context<Self>) {
        if self.batch_cancel.is_some() {
            self.push_toast("A Library analysis batch is already running", cx);
            return;
        }
        let digests = self.lang_digests();
        let entries: Vec<hanstat::history::Entry> = match ids {
            Some(ref set) => self
                .store
                .history
                .all()
                .filter(|e| set.contains(&e.id))
                .cloned()
                .collect(),
            None => self.store.history.rows(self.library_lang).to_vec(),
        };
        let jobs: Vec<BatchJob> = entries
            .into_iter()
            .map(|entry| {
                let joined = digests[entry.stats.language.lang()].joined();
                BatchJob::Full {
                    entry,
                    inputs_joined: joined,
                }
            })
            .collect();
        if jobs.is_empty() {
            self.push_toast("No books to re-analyse", cx);
            return;
        }
        let n = jobs.len();
        self.push_toast(format!("Re-analysing {n} book(s) in background…"), cx);
        self.run_batch_jobs("Re-analysing", jobs, cx);
    }

    /// Import and analyse a list of local book files in the background, adding
    /// each one to the Library as it completes.
    pub fn enqueue_import_paths(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        self.enqueue_import_paths_inner(paths, true, cx);
    }

    pub fn enqueue_synced_import_paths(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.enqueue_import_paths_inner(paths, false, cx);
    }

    pub(super) fn enqueue_import_paths_inner(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let jobs: Vec<BatchJob> = paths
            .into_iter()
            .map(|path| BatchJob::Import { path, manual })
            .collect();
        if self.batch_cancel.is_none() {
            self.run_batch_jobs("Importing books", jobs, cx);
            return;
        }
        // If another batch (e.g. auto-refresh) is active, still import these
        // user-selected files sequentially without cancelling the first batch.
        let seg_kind = self.default_segmenter;
        let settings = self.store.settings.clone();
        let known_settings = self.store.known.clone();
        cx.spawn(async move |this, cx| {
            let mut added = 0usize;
            let mut manual_langs: Vec<Lang> = Vec::new();
            let mut last_rebuild = Instant::now() - Duration::from_secs(1);
            for job in jobs {
                let BatchJob::Import { path, manual } = job else {
                    continue;
                };
                let s = settings.clone();
                let k = known_settings.clone();
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        analyze_book_full(None, &path, None, seg_kind, &s, &k).map(|(_, entry)| {
                            let cover = crate::store::load_cover_from_disk(&entry.id);
                            (entry, cover)
                        })
                    })
                    .await;
                if let Ok((entry, cover)) = res {
                    added += 1;
                    let eid = entry.id.clone();
                    if manual {
                        record_manual_book_addition(&eid);
                        let l = entry.stats.language.lang();
                        if !manual_langs.contains(&l) {
                            manual_langs.push(l);
                        }
                    }
                    let do_rebuild = last_rebuild.elapsed() >= Duration::from_millis(500);
                    if do_rebuild {
                        last_rebuild = Instant::now();
                    }
                    let _ = this.update(cx, |app, cx| {
                        let _ = app.store.history.record(entry, false);
                        if let Some(asset) = cover {
                            app.store.covers.insert(eid, asset);
                        }
                        if do_rebuild {
                            app.store.rebuild_books_from_history();
                        }
                        cx.notify();
                    });
                }
            }
            if added > 0 {
                let _ = this.update(cx, |app, cx| {
                    app.store.rebuild_books_from_history();
                    app.trigger_library_recompute(cx);
                    app.push_toast(format!("Imported & analysed {added} book(s)"), cx);
                    if !manual_langs.is_empty() {
                        app.maybe_prompt_new_languages(&manual_langs, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub fn stop_batch_analysis(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.batch_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.batch_status = None;
        self.push_toast("Stopped background book analysis", cx);
    }

    pub(super) fn run_batch_jobs(
        &mut self,
        label: &'static str,
        jobs: Vec<BatchJob>,
        cx: &mut Context<Self>,
    ) {
        let total = jobs.len();
        if total == 0 {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.batch_cancel = Some(cancel.clone());
        let seg_kind = self.default_segmenter;
        let settings = self.store.settings.clone();
        let known_settings = self.store.known.clone();
        let know = self.lang_knowledge();

        self.batch_status = Some(format!("{label}: 1 of {total}…"));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let mut updated_any = false;
            let mut manual_langs: Vec<Lang> = Vec::new();
            let mut last_rebuild = Instant::now() - Duration::from_secs(1);
            let mut failed = 0usize;
            for (idx, job) in jobs.into_iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let title = match &job {
                    BatchJob::CoverageOnly { entry, .. } | BatchJob::Full { entry, .. } => {
                        entry.title.clone()
                    }
                    BatchJob::Import { path, .. } => path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("book")
                        .to_owned(),
                };
                let status_line = format!("{label}: {} of {total}: {title}", idx + 1);
                let alive = this
                    .update(cx, |app, cx| {
                        app.batch_status = Some(status_line);
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }

                let s = settings.clone();
                let k = known_settings.clone();
                let kn = know.clone();
                let c = cancel.clone();
                type BatchOutcome = (
                    hanstat::history::Entry,
                    bool,
                    bool,
                    Option<String>,
                    Option<crate::store::CoverAsset>,
                );
                let outcome: Option<BatchOutcome> = cx
                    .background_executor()
                    .spawn(async move {
                        if c.load(Ordering::Relaxed) {
                            return None;
                        }
                        match job {
                            BatchJob::CoverageOnly {
                                entry,
                                inputs_joined,
                            } => {
                                let know = &kn[entry.stats.language.lang()];
                                coverage_only_refresh(&entry, &s, know, &inputs_joined)
                                    .map(|e| (e, false, false, None, None))
                            }
                            BatchJob::Full {
                                entry,
                                inputs_joined,
                            } => {
                                let know = &kn[entry.stats.language.lang()];
                                let orig_id = entry.id.clone();
                                let had_large =
                                    hanstat::history::large_cover_path(&orig_id).is_file();
                                let had_small = hanstat::history::cover_path(&orig_id).is_file();
                                match reanalyse_library_entry(
                                    &entry,
                                    seg_kind,
                                    &s,
                                    &k,
                                    know,
                                    &inputs_joined,
                                    &c,
                                ) {
                                    Ok(e) => {
                                        let id_changed = e.id != orig_id;
                                        let cover_added = id_changed
                                            || (!had_large
                                                && hanstat::history::large_cover_path(&e.id)
                                                    .is_file())
                                            || (!had_small
                                                && hanstat::history::cover_path(&e.id).is_file());
                                        let new_cover = cover_added
                                            .then(|| crate::store::load_cover_from_disk(&e.id))
                                            .flatten();
                                        let replaced_old_id = id_changed.then_some(orig_id);
                                        Some((e, false, false, replaced_old_id, new_cover))
                                    }
                                    Err(_) => None,
                                }
                            }
                            BatchJob::Import { path, manual } => {
                                match analyze_book_full(None, &path, None, seg_kind, &s, &k) {
                                    Ok((_, e)) => {
                                        if manual {
                                            record_manual_book_addition(&e.id);
                                        }
                                        let new_cover = crate::store::load_cover_from_disk(&e.id);
                                        Some((e, true, manual, None, new_cover))
                                    }
                                    Err(_) => None,
                                }
                            }
                        }
                    })
                    .await;

                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                match outcome {
                    Some((entry, is_import, is_manual, replaced_old_id, new_cover)) => {
                        updated_any = true;
                        if is_import && is_manual {
                            let l = entry.stats.language.lang();
                            if !manual_langs.contains(&l) {
                                manual_langs.push(l);
                            }
                        }
                        let eid = entry.id.clone();
                        let do_rebuild = last_rebuild.elapsed() >= Duration::from_millis(500);
                        if do_rebuild {
                            last_rebuild = Instant::now();
                        }
                        let _ = this.update(cx, |app, cx| {
                            if is_import {
                                let _ = app.store.history.record(entry, false);
                            } else {
                                let _ = app.store.history.refresh(entry);
                            }
                            if let Some(asset) = new_cover {
                                app.store.covers.insert(eid, asset);
                            }
                            if let Some(old_id) = replaced_old_id
                                && app.store.history.find(&old_id).is_none()
                            {
                                app.store.covers.remove(&old_id);
                            }
                            if do_rebuild {
                                app.store.rebuild_books_from_history();
                            }
                            cx.notify();
                        });
                    }
                    None => {
                        failed += 1;
                    }
                }
            }

            let cancelled = cancel.load(Ordering::Relaxed);
            let _ = this.update(cx, |app, cx| {
                if app
                    .batch_cancel
                    .as_ref()
                    .is_some_and(|cur| Arc::ptr_eq(cur, &cancel))
                {
                    app.batch_cancel = None;
                    app.batch_status = None;
                }
                if updated_any {
                    app.store.rebuild_books_from_history();
                    app.trigger_library_recompute(cx);
                }
                if !cancelled && !manual_langs.is_empty() {
                    app.maybe_prompt_new_languages(&manual_langs, cx);
                }
                if !cancelled && failed > 0 && label != "Updating the Library" {
                    app.push_toast(
                        format!("{label} finished ({failed} file(s) could not be analysed)"),
                        cx,
                    );
                } else if !cancelled && label != "Updating the Library" && updated_any {
                    app.push_toast(format!("{label} complete ({total} book(s))"), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn step_reading_period(&mut self, dir: i32, cx: &mut Context<Self>) {
        let anchor = self.reading_anchor_day.unwrap_or(self.store.summary.today);
        let (y, m, _) = rs::civil(anchor as i64);
        let next = match self.reading_unit {
            ReadingUnit::All => anchor,
            ReadingUnit::Day => anchor + dir,
            ReadingUnit::Week => anchor + 7 * dir,
            ReadingUnit::Month => {
                let total_m = m as i64 - 1 + dir as i64;
                let ny = y + total_m.div_euclid(12);
                let nm = total_m.rem_euclid(12) + 1;
                rs::days_from_civil(ny, nm, 1) as i32
            }
            ReadingUnit::Year => rs::days_from_civil(y + dir as i64, 1, 1) as i32,
        };
        self.reading_anchor_day = Some(next);
        cx.notify();
    }

    pub fn edit_reading_dates(&mut self, id: &str, cx: &mut Context<Self>) {
        self.open_reading_dates(vec![id.to_owned()], false, false, cx);
    }

    pub fn edit_book_series(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(title) = self
            .store
            .books
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.title.clone())
            .or_else(|| {
                self.store
                    .open_book
                    .as_ref()
                    .filter(|o| o.id == id)
                    .map(|o| o.title.clone())
            })
        else {
            return;
        };
        let existing = self.store.settings.book_series.get(id).cloned();
        let cur_name = existing
            .as_ref()
            .and_then(|o| o.series.clone())
            .unwrap_or_default();
        let cur_vol = existing
            .as_ref()
            .and_then(|o| o.series_index_tenths)
            .filter(|&t| t > 0)
            .map(|t| {
                if t % 10 == 0 {
                    format!("{}", t / 10)
                } else {
                    format!("{}.{}", t / 10, t % 10)
                }
            })
            .unwrap_or_default();
        let has_existing = existing.as_ref().is_some_and(|o| o.series.is_some());
        let series_in = cx.new(|cx| {
            let mut field = TextInput::new("Series name (e.g. 三体)", None, cx);
            field.set_value(cur_name);
            field
        });
        let vol_in = cx.new(|cx| {
            let mut field = TextInput::new("Volume # (e.g. 1 or 2.5)", None, cx);
            field.set_value(cur_vol);
            field
        });
        self.book_series_edit = Some(BookSeriesEdit {
            book_id: id.to_owned(),
            title,
            has_existing,
            series: series_in,
            volume: vol_in,
            error: None,
        });
        self.push_modal(ActiveModal::EditSeries);
        cx.notify();
    }

    pub fn save_book_series(&mut self, clear: bool, cx: &mut Context<Self>) {
        let Some(form) = self.book_series_edit.clone() else {
            return;
        };
        let now_ms = crate::sync_backend::now_unix_ms();
        if clear {
            self.store.settings.book_series.insert(
                form.book_id.clone(),
                hanstat::settings::BookSeriesOverride {
                    series: None,
                    series_index_tenths: None,
                    updated_at: now_ms,
                },
            );
        } else {
            let name = form.series.read(cx).value.trim().to_owned();
            let vol_raw = form.volume.read(cx).value.trim().to_owned();
            if name.is_empty() {
                self.store.settings.book_series.insert(
                    form.book_id.clone(),
                    hanstat::settings::BookSeriesOverride {
                        series: None,
                        series_index_tenths: None,
                        updated_at: now_ms,
                    },
                );
            } else {
                let tenths = if vol_raw.is_empty() {
                    Some(10)
                } else {
                    match vol_raw.parse::<f64>() {
                        Ok(v) if v.is_finite() && v > 0.0 && v <= 10_000.0 => {
                            Some((v * 10.0).round().max(1.0) as u32)
                        }
                        _ => {
                            if let Some(f) = self.book_series_edit.as_mut() {
                                f.error = Some(
                                    "Volume must be a positive number (e.g. 1 or 2.5)".to_owned(),
                                );
                            }
                            cx.notify();
                            return;
                        }
                    }
                };
                self.store.settings.book_series.insert(
                    form.book_id.clone(),
                    hanstat::settings::BookSeriesOverride {
                        series: Some(name),
                        series_index_tenths: tenths,
                        updated_at: now_ms,
                    },
                );
            }
        }
        let _ = self.store.settings.save();
        self.store.books_rev = self.store.books_rev.wrapping_add(1);
        self.book_series_edit = None;
        self.active_modal = None;
        self.auto_refresh_done_key = None;
        self.trigger_library_recompute(cx);
        self.push_toast(
            if clear {
                "Series override cleared"
            } else {
                "Series updated"
            },
            cx,
        );
        cx.notify();
    }

    pub fn open_reading_dates(
        &mut self,
        ids: Vec<String>,
        bulk: bool,
        finishing: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = ids.first() else {
            self.push_toast("No unread books selected".to_owned(), cx);
            return;
        };
        let existing = self.store.known.read_book(id);
        let title = if ids.len() > 1 {
            format!("Apply the same dates to {} books", ids.len())
        } else if let Some(m) = existing {
            m.title.clone()
        } else if let Some(b) = self.store.books.iter().find(|b| b.id == *id) {
            b.title.clone()
        } else {
            return;
        };
        let (start, end) = rs::with(|st| {
            let today = rs::day_of(crate::store::now_unix(), &st.settings);
            if let Some(m) = existing {
                (
                    m.started,
                    m.finished.unwrap_or_else(|| {
                        if m.read == 0 {
                            today
                        } else {
                            rs::day_of(m.read, &st.settings)
                        }
                    }),
                )
            } else {
                let first = (ids.len() == 1)
                    .then(|| {
                        st.started_day(id)
                            .or_else(|| st.books.get(id)?.days.keys().next().copied())
                    })
                    .flatten();
                (first, today)
            }
        });
        let input = |day: Option<i32>, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut field = TextInput::new("YYYY-MM-DD", None, cx);
                field.set_value(day.map(rs::date).unwrap_or_default());
                field
            })
        };
        self.reading_dates = Some(ReadingDates {
            ids,
            title,
            editing: existing.is_some(),
            finishing,
            bulk,
            start: input(start, cx),
            end: input(Some(end), cx),
            error: None,
        });
        self.push_modal(ActiveModal::ReadingDates);
        cx.notify();
    }

    pub fn save_reading_dates(&mut self, unmark: bool, cx: &mut Context<Self>) {
        let Some(form) = self.reading_dates.as_mut() else {
            return;
        };
        let result = if unmark {
            Ok(None)
        } else {
            modals::parse_reading_dates(
                &form.start.read(cx).value,
                &form.end.read(cx).value,
                rs::with(|st| rs::day_of(crate::store::now_unix(), &st.settings)),
            )
            .map(Some)
        };
        let result = result.and_then(|dates| {
            self.store.save_read_marks(
                &form.ids,
                dates,
                self.plan_settings.read_percent,
                self.plan_settings.read_min_count,
                self.fold_trad_simp,
            )
        });
        if let Err(message) = result {
            form.error = Some(message);
            cx.notify();
            return;
        }
        if form.finishing && !unmark {
            let id = &form.ids[0];
            if let Some(book) = self.store.books.iter().find(|b| b.id == *id) {
                rs::edit(|st| {
                    let b = st.books.entry(id.clone()).or_default();
                    b.title.clone_from(&book.title);
                    b.lang = book.lang;
                    b.finished = Some(crate::store::now_unix());
                });
                rs::book_changed(id);
                let _ = rs::save();
                self.store.refresh_reading_summary();
            }
        }
        if form.bulk {
            self.lib_selected_ids.clear();
        }
        let message = if unmark {
            "Unmarked as read"
        } else if form.editing {
            "Reading dates saved"
        } else {
            "Marked as read"
        };
        self.reading_dates = None;
        self.active_modal = None;
        self.trigger_library_recompute(cx);
        if self.route == Route::Book {
            self.trigger_book_analysis(cx);
        }
        self.push_toast(message.to_owned(), cx);
    }

    /// Keep only the start date of the dates dialog: the books stay unread.
    /// Left blank, it takes away the one given before.
    pub fn save_start_date(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.reading_dates.as_mut() else {
            return;
        };
        let (today, had) = rs::with(|st| {
            (
                rs::day_of(crate::store::now_unix(), &st.settings),
                form.ids.iter().any(|id| st.started_day(id).is_some()),
            )
        });
        let day = match modals::parse_start_date(&form.start.read(cx).value, today) {
            Ok(None) if !had => Err("Enter the start date.".to_owned()),
            day => day,
        };
        let day = match day {
            Ok(day) => day,
            Err(message) => {
                form.error = Some(message);
                cx.notify();
                return;
            }
        };
        rs::set_started(&form.ids, day);
        if let Err(message) = rs::save() {
            form.error = Some(message);
            cx.notify();
            return;
        }
        if form.bulk {
            self.lib_selected_ids.clear();
        }
        self.reading_dates = None;
        self.active_modal = None;
        let message = if day.is_some() {
            "Start date saved"
        } else {
            "Start date removed"
        };
        self.push_toast(message.to_owned(), cx);
    }

    pub fn unmark_book_read(&mut self, id: &str) {
        let _ = self.store.save_read_marks(
            &[id.to_owned()],
            None,
            self.plan_settings.read_percent,
            self.plan_settings.read_min_count,
            self.fold_trad_simp,
        );
    }

    pub(super) fn reload_synced_plan_settings(&mut self, cx: &mut Context<Self>) -> bool {
        let (fresh, _) = plan_core::Settings::load();
        let rule_changed = fresh.read_percent != self.plan_settings.read_percent
            || fresh.read_min_count != self.plan_settings.read_min_count;
        if fresh != self.plan_settings {
            self.plan_settings = fresh;
            self.sync_numeric_inputs(cx);
        }
        rule_changed
    }

    /// Re-apply `(read_percent, read_min_count)` to already-marked-read books
    /// (when `reselect_books` is true) and recompute cross-book learned words
    /// (`known::across_books`) off the UI thread, then merge into live `known.json`.
    pub fn trigger_read_rule_reconcile(
        &mut self,
        reselect_books: bool,
        debounce_ms: u64,
        always_recompute: bool,
        cx: &mut Context<Self>,
    ) {
        self.read_rule_gen = self.read_rule_gen.wrapping_add(1);
        let run_gen = self.read_rule_gen;
        let snapshots = self.store.read_book_snapshots();
        let has_active_read = snapshots.iter().any(|b| !b.no_words);
        let has_any_across = Lang::ALL
            .into_iter()
            .any(|l| !self.store.known.across_for(l).is_empty());
        if !has_active_read && !has_any_across {
            if always_recompute {
                self.trigger_library_recompute(cx);
                if self.route == Route::Book {
                    self.trigger_book_analysis(cx);
                }
            }
            return;
        }
        let percent = self.plan_settings.read_percent;
        let min_count = self.plan_settings.read_min_count;
        let fold_zh = self.fold_trad_simp;
        let hist_path = hanstat::history::History::path();
        cx.spawn(async move |this, cx| {
            if debounce_ms > 0 {
                cx.background_executor()
                    .timer(Duration::from_millis(debounce_ms))
                    .await;
                let still_current = this
                    .update(cx, |app, _| app.read_rule_gen == run_gen)
                    .unwrap_or(false);
                if !still_current {
                    return;
                }
            }
            let update = cx
                .background_executor()
                .spawn(async move {
                    crate::store::compute_read_rule_update(
                        &hist_path,
                        &snapshots,
                        percent,
                        min_count,
                        fold_zh,
                        reselect_books,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.read_rule_gen != run_gen {
                    return;
                }
                let changed = app.store.apply_read_rule_update(update).unwrap_or(false);
                if changed || always_recompute {
                    app.trigger_library_recompute(cx);
                    if app.route == Route::Book {
                        app.trigger_book_analysis(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Persist a change to `plan_settings.read_percent` or `read_min_count`,
    /// re-apply it to already-marked books and across-books vocabulary, and
    /// refresh the Library & Reading Path.
    pub fn on_read_rule_changed(&mut self, debounce_ms: u64, cx: &mut Context<Self>) {
        let _ = self.plan_settings.save();
        crate::sync_backend::touch_sync_settings(&["reading_plan"]);
        self.trigger_read_rule_reconcile(true, debounce_ms, true, cx);
    }

    pub fn save_left_out(&mut self) {
        self.store.save_left_out(&mut self.plan_settings);
    }

    pub fn mark_word_known_for(&mut self, word: &str, lang: Lang, cx: &mut Context<Self>) {
        if !lang.is_zh() {
            self.store.known.set_lang_known_by_hand(lang, word, true);
        } else {
            self.store
                .known
                .set_known_by_hand(word, true, self.fold_trad_simp);
        }
        let _ = self.store.known.save();
        // A form marked on its own makes its dictionary form known too, as
        // the recompute will have it.
        let forms = self.store.known.dictionary_forms(lang, [word]);
        self.edit_knowledge(lang, |k| {
            k.add_listed(
                forms.iter().map(String::as_str).chain([word]),
                "Known".to_owned(),
            );
        });
        self.schedule_vocab_recompute(self.full_analysis.is_some(), cx);
        self.push_toast(format!("Marked “{word}” known"), cx);
    }

    /// Force `word` as a name in `lang`: Chinese in the user dictionary file,
    /// other languages in their own list in `known.json`.
    pub(super) fn save_forced_name(&mut self, lang: Lang, word: &str) {
        if let Some(lw) = self.store.known.lang_words_mut(lang) {
            if !lw.names.iter().any(|w| w == word) {
                lw.names.push(word.to_owned());
                let _ = self.store.known.save();
            }
        } else {
            let (mut words, _) = hanstat::load_user_dict();
            if !words.iter().any(|w| w == word) {
                words.push(word.to_owned());
                let _ = hanstat::save_user_dict(&words);
                crate::views::vocab_modal::invalidate_user_dict_cache();
            }
        }
    }

    pub fn add_user_name(&mut self, word: &str, cx: &mut Context<Self>) {
        let lang = self
            .full_analysis
            .as_ref()
            .map_or(Lang::Zh, |a| a.book.lang);
        self.save_forced_name(lang, word);
        self.user_names.insert(word.to_owned());
        self.auto_refresh_done_key = None;
        crate::reader_state::invalidate_word_mark_cache();
        if let Some(a) = &mut self.full_analysis {
            std::sync::Arc::make_mut(&mut a.suggestions).retain(|c| c.word != word);
        }
        self.push_toast(
            format!("Added “{word}” to Names & terms — re-analysing…"),
            cx,
        );
        if self.store.open_book.is_some() {
            self.trigger_book_analysis(cx);
        } else {
            self.trigger_library_recompute(cx);
        }
    }

    pub fn toggle_book_section(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(a) = &mut self.full_analysis
            && let Some(slot) = a.included.get_mut(idx)
        {
            *slot = !*slot;
            let mut analysis_clone = a.clone();
            let settings = self.store.settings.clone();
            let known = self.store.known.clone();
            self.book_analysis_gen = self.book_analysis_gen.wrapping_add(1);
            let run_gen = self.book_analysis_gen;
            let known_rev = self.known_rev;
            self.book_analyzing = true;
            cx.notify();
            cx.spawn(async move |this, cx| {
                let (updated, entry) = cx
                    .background_executor()
                    .spawn(async move {
                        let entry = rebuild_book_report(&mut analysis_clone, &settings, &known);
                        (analysis_clone, entry)
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.book_analysis_gen == run_gen {
                        app.book_analyzing = false;
                        let _ = app.store.history.refresh(entry);
                        app.store.rebuild_books_from_history();
                        app.full_analysis = Some(updated);
                        app.trigger_library_recompute(cx);
                        if app.known_rev != known_rev {
                            app.schedule_vocab_recompute(true, cx);
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub fn export_collection_png(&mut self, cx: &mut Context<Self>) {
        let lang = self.library_lang;
        let lang_label = lang.name();
        let vocab = self.lib_vocab_stats.as_ref().filter(|s| s.lang == lang);
        let style_on = self.store.settings.writing_style;
        let books_in_lang: Vec<crate::store::BookRow> = self
            .store
            .books
            .iter()
            .filter(|b| b.lang == lang)
            .cloned()
            .collect();
        if books_in_lang.is_empty() {
            self.push_toast("No books in this library to export", cx);
            return;
        }
        let finished_books = books_in_lang.iter().filter(|b| b.marked_read).count();
        let total_chars: u64 = books_in_lang.iter().map(|b| b.han_total).sum();
        let unique_words = vocab.map(|v| v.unique_words as u64).unwrap_or(0);
        let mut w_known = 0.0_f64;
        let mut w_den = 0.0_f64;
        let mut export_books: Vec<crate::book_report_export::CollectionExportBook> = Vec::new();
        for b in &books_in_lang {
            let cov = vocab
                .and_then(|s| s.book_known_now.get(&b.id).copied())
                .or(b.known_pct);
            if let Some(p) = cov
                && b.words_total > 0
            {
                w_known += p * b.words_total as f64;
                w_den += b.words_total as f64;
            }
            let style_offset = if style_on {
                vocab
                    .and_then(|s| s.style_offsets.get(&b.id).copied())
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            export_books.push(crate::book_report_export::CollectionExportBook {
                id: b.id.clone(),
                title: b.title.clone(),
                format: b.format.clone(),
                chars: b.han_total,
                known_pct: cov,
                style_offset,
                progress_pct: (b.progress * 100.0).round().clamp(0.0, 100.0) as u8,
                marked_read: b.marked_read,
                cover: None,
            });
        }
        let data = crate::book_report_export::CollectionExportData {
            language_label: lang_label.to_owned(),
            date: hanstat::reading_stats::local_now()
                .strftime("%Y-%m-%d")
                .to_string(),
            total_books: books_in_lang.len(),
            finished_books,
            total_chars,
            unique_words,
            weighted_known_pct: (w_den > 0.0).then_some(w_known / w_den),
            books: export_books,
        };
        let theme_id = self
            .store
            .settings
            .theme
            .palette_id(self.system_dark)
            .to_owned();
        let default_name = format!("Yedu {lang_label} library.png");
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PNG image (.png)", &["png"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let dest = handle.path().to_path_buf();
            let dest_disp = dest.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let mut data = data;
                    for b in data.books.iter_mut().take(36) {
                        b.cover = [
                            hanstat::history::cover_path(&b.id),
                            hanstat::history::large_cover_path(&b.id),
                        ]
                        .into_iter()
                        .find_map(|p| image::open(p).ok());
                    }
                    crate::book_report_export::save_collection_png(&data, &theme_id, &dest)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved library PNG to {dest_disp}"), cx),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if route == Route::Comics && !self.store.settings.comics {
            return;
        }
        if route == Route::Review && !self.store.settings.review {
            return;
        }
        if self.route == Route::Review && route != Route::Review && self.review.return_to.is_none()
        {
            self.leave_study(cx);
        }
        if self.vn_auto.running && route != Route::Reader {
            self.stop_vn_auto();
        }
        self.open_menu = None;
        self.home_cover_menu = None;
        self.stats_book_menu = None;
        self.lib_diff_menu_open = false;
        self.book_export_open = false;
        self.book_more_open = false;
        match (self.route == Route::Comics, route == Route::Comics) {
            (true, false) => self.leave_comics(cx),
            (false, true) => self.enter_comics(cx),
            _ => {}
        }
        let leaving_reader = self.route == Route::Reader && route != Route::Reader;
        if route == Route::Reader && self.route != Route::Reader {
            self.reader_return_route = self.route;
            self.reader_bar_hovered = false;
            self.reader_timer.reset();
            if !self.reader_timer.paused && self.review.return_to.is_none() {
                let prog = self.current_open_book_progress();
                self.reader_timer
                    .ensure_started(crate::store::now_unix(), prog);
            }
        }
        if self.route != route {
            self.route = route;
            self.route_epoch += 1;
            self.comics.home_is_old |= route == Route::Home;
            if route == Route::Review {
                self.maybe_offer_catch_up(cx);
            }
            if route == Route::Progress {
                crate::views::progress::vocabulary::entered(self, cx)
            }
        }
        if leaving_reader {
            if let Some(b) = &self.store.open_book {
                let (bid, sp) = (b.id.clone(), b.current_chapter as u32);
                self.lt_on_reader_close(&bid, sp);
            }
            #[cfg(feature = "lastingtales")]
            {
                self.lt_last_reader_pos = None;
            }
            self.tts.stop();
            self.tts.clear_error();
            self.reader_tts_playing = false;
            self.close_reader_overlays();
            // Leaving the reader always stops tracking and shows the session summary if > 5 min.
            self.finish_reading_session(true, true, false, cx);
            self.trigger_library_recompute(cx);
        }
        if leaving_reader
            && self.dropbox_config.auto_sync
            && is_dropbox_connected()
            && !self.dropbox_syncing
        {
            self.dropbox_startup_done = true;
            self.dropbox_last_auto_sync = Instant::now();
            self.sync_dropbox_internal(false, cx);
        }
        cx.notify();
    }

    pub fn open_library_stats(&mut self, cx: &mut Context<Self>) {
        self.library_tab = LibraryTab::Stats;
        self.library_stats_sub = LibraryStatsSub::Reading;
        self.navigate(Route::Library, cx);
    }

    /// Set the Books table's sort and remember it.
    pub fn set_library_sort(&mut self, sort: LibrarySort, asc: bool) {
        self.library_sort = sort;
        self.library_sort_asc = asc;
        let key = sort.saved_key();
        let s = &mut self.store.settings;
        if s.library_sort != key || s.library_sort_asc != asc {
            s.library_sort = key;
            s.library_sort_asc = asc;
            let _ = s.save();
            touch_sync_settings(&["column_layout"]);
        }
    }

    /// Set the Books table's read-status filter and remember it.
    pub fn set_library_read(&mut self, f: ReadFilter) {
        self.library_read = f;
        if self.store.settings.library_read != Some(f) {
            self.store.settings.library_read = Some(f);
            let _ = self.store.settings.save();
        }
    }

    /// Auto-detect series names and volume numbers across Library books (or one newly imported book)
    /// without overwriting explicit manual series overrides.
    pub fn auto_detect_library_series(
        &mut self,
        only_book_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> usize {
        use hanstat::series;
        let named: Vec<(series::Volume, String)> = self
            .store
            .books
            .iter()
            .map(|b| series::named(&b.title, None))
            .collect();
        let vols: Vec<series::Volume> = named.iter().map(|(v, _)| v.clone()).collect();
        let groups = series::group(&vols);
        let mut names: std::collections::HashMap<u32, String> = std::collections::HashMap::new();
        for (i, g) in groups.iter().enumerate() {
            if let Some((gid, _)) = g {
                names.entry(*gid).or_insert_with(|| named[i].1.clone());
            }
        }
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        let mut matched = 0usize;
        for (i, g) in groups.into_iter().enumerate() {
            let Some((gid, vol)) = g else {
                continue;
            };
            let book_id = &self.store.books[i].id;
            if let Some(target) = only_book_id
                && book_id != target
            {
                continue;
            }
            if let Some(existing) = self.store.settings.book_series.get(book_id)
                && (existing
                    .series
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                    || existing.updated_at > 0)
            {
                continue;
            }
            let Some(series_name) = names.get(&gid) else {
                continue;
            };
            let idx_tenths = vol.first().copied().filter(|&v| v > 0);
            self.store.settings.book_series.insert(
                book_id.clone(),
                hanstat::settings::BookSeriesOverride {
                    series: Some(series_name.clone()),
                    series_index_tenths: idx_tenths,
                    updated_at: now_ms,
                },
            );
            matched += 1;
        }
        if matched > 0 {
            self.store.books_rev = self.store.books_rev.wrapping_add(1);
            let _ = self.store.settings.save();
            crate::sync_backend::touch_sync_settings(&["reading_speeds"]);
            cx.notify();
        }
        matched
    }

    /// Bulk-reset reading stats and saved reading positions for all currently selected Library books.
    pub fn bulk_reset_selected_books(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.lib_selected_ids.iter().cloned().collect();
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        let mut resets = Vec::new();
        for id in &ids {
            let reset_ts_ms = now_ms.max(rs::max_book_timestamp_ms(id));
            rs::reset_book(id);
            resets.push((id, reset_ts_ms));
            if let Some(b) = self.store.books.iter_mut().find(|b| b.id == *id) {
                b.progress = 0.0;
                b.read_secs = 0.0;
                b.read_chars = 0;
                b.last_read = None;
                b.finished = false;
                b.extra.time_read_secs = 0.0;
                b.extra.chars_read = 0;
                b.extra.listen_secs = 0.0;
                b.extra.sessions = 0;
                b.extra.days_read = 0;
                b.extra.first_read = None;
                b.extra.last_read_day = None;
                b.extra.finished_at = None;
            }
        }
        let _ = rs::save();
        let _ = hanstat::android_lan_core::revisions::Revisions::update(|revs| {
            for (id, _) in &resets {
                revs.forget(id);
            }
        });
        let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|ts| {
            for (id, at) in &resets {
                ts.record_book_reset(id, *at);
            }
        });
        self.lib_selected_ids.clear();
        self.store.books_rev = self.store.books_rev.wrapping_add(1);
        self.store.refresh_reading_summary();
        self.push_toast(format!("Reset reading stats for {n} book(s)"), cx);
        cx.notify();
    }
}
