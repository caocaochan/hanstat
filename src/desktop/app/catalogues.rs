//! The book catalogues.

use super::*;

impl YeduApp {
    pub fn save_catalogue_prefs(&self) {
        let prefs = CataloguePrefs {
            levels: self.du_level_filter.clone(),
            kind: self.du_kind_filter.map(str::to_owned),
            sort: self.du_sort,
            hide_imported: self.du_hide_imported,
            include_notes: Some(self.jj_include_notes),
            blank_lines: Some(self.jj_blank_lines_new),
            cp_include_notes: Some(self.cp_include_notes),
            cp_blank_lines: Some(self.cp_blank_lines_new),
            my_blank_lines: Some(self.my_blank_lines_new),
            duru_hide_imported: self.duru_hide_imported,
        };
        if let Ok(bytes) = serde_json::to_vec(&prefs) {
            let _ = hanstat::saver::write(&CataloguePrefs::path(), bytes);
        }
    }

    pub fn set_duchinese_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.store.settings.duchinese.enabled = enabled;
        if !enabled {
            if self.catalogue_tab == CatalogueTab::DuChinese {
                self.catalogue_tab = CatalogueTab::Jjwxc;
            }
            self.du_entries.clear();
            self.du_loading = false;
            self.du_show_signin = false;
            self.du_estimate_gen = self.du_estimate_gen.wrapping_add(1);
            self.du_estimate_remaining = None;
            self.du_estimate_paused = None;
        }
        let _ = self.store.settings.save();
        cx.notify();
    }

    pub fn refresh_duchinese_imported(&mut self, cx: &mut Context<Self>) {
        let books: Vec<(String, std::path::PathBuf)> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.path.clone()))
            .collect();
        cx.spawn(async move |this, cx| {
            let map = cx
                .background_executor()
                .spawn(async move { scan_imported_duchinese_books(&books) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.du_imported_books = map;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn load_duchinese_catalogue(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.duchinese.enabled || self.du_loading {
            return;
        }
        self.refresh_duchinese_imported(cx);
        self.du_loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fetch_duchinese_catalogue() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.du_loading = false;
                if !app.store.settings.duchinese.enabled {
                    cx.notify();
                    return;
                }
                match res {
                    Ok(list) => {
                        app.push_toast(format!("Loaded {} DuChinese titles", list.len()), cx);
                        app.du_entries = list;
                        app.fetch_duchinese_covers_batch(cx);
                        app.refresh_duchinese_estimates(cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn load_slow_chinese_catalogue(&mut self, cx: &mut Context<Self>) {
        if self.slow_loading {
            return;
        }
        self.slow_loading = true;
        let books: Vec<_> = self
            .store
            .books
            .iter()
            .filter(|b| {
                b.path
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("epub"))
            })
            .map(|b| (b.id.clone(), b.path.clone()))
            .collect();
        cx.spawn(async move |this, cx| {
            let (cached, imported) = cx
                .background_executor()
                .spawn(async move {
                    let cached = crate::catalogues_backend::cached_slow_archive();
                    let imported = books
                        .into_iter()
                        .filter_map(|(id, path)| {
                            crate::catalogues_backend::slow_episode_key(&path).map(|key| (key, id))
                        })
                        .collect::<Vec<_>>();
                    (cached, imported)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.slow_episodes.is_empty() {
                    app.slow_episodes = cached;
                }
                for (key, id) in imported {
                    app.slow_imported.entry(key).or_insert(id);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fetch_slow_chinese_catalogue() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.slow_loading = false;
                match res {
                    Ok(list) => {
                        app.push_toast(format!("Loaded {} Slow Chinese episodes", list.len()), cx);
                        app.slow_episodes = list;
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn import_slow_chinese_ep(&mut self, ep: SlowEpisode, cx: &mut Context<Self>) {
        let with_audio = !self.slow_transcript_only;
        self.push_toast(
            format!(
                "Downloading “{}”{}…",
                ep.title,
                if with_audio {
                    " (with audio)"
                } else {
                    " (transcript)"
                }
            ),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let title = ep.title.clone();
            let key = ep.path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { download_slow_chinese_episode_opts(&ep, with_audio) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(path) => {
                    app.active_modal = None;
                    match app.open_path_in_reader(&path, Some(&title), true, cx) {
                        Ok(()) => {
                            if let Some(book) = app.store.open_book.as_ref() {
                                app.slow_imported.insert(key, book.id.clone());
                            }
                            app.push_toast(format!("Imported “{title}”"), cx);
                            app.maybe_prompt_new_languages(&[Lang::Zh], cx);
                        }
                        Err(e) => app.push_toast(e, cx),
                    }
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn sign_in_duchinese_email(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.duchinese.enabled {
            return;
        }
        let email = self.du_email_input.read(cx).value.trim().to_owned();
        let pass = self.du_password_input.read(cx).value.clone();
        if email.is_empty() || pass.is_empty() {
            self.push_toast("Enter both DuChinese email and password", cx);
            return;
        }
        self.push_toast("Signing in to DuChinese…", cx);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { duchinese_sign_in(&email, &pass) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if !app.store.settings.duchinese.enabled {
                    return;
                }
                match res {
                    Ok(msg) => {
                        app.du_show_signin = false;
                        app.du_estimate_paused = None;
                        app.du_estimate_failed.clear();
                        release_duchinese_hold();
                        app.push_toast(msg, cx);
                        app.load_duchinese_catalogue(cx);
                    }
                    Err(e) => app.push_toast(format!("DuChinese sign-in failed: {e}"), cx),
                }
            });
        })
        .detach();
    }

    pub fn sign_in_duchinese_cookie(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.duchinese.enabled {
            return;
        }
        let raw = self.du_cookie_input.read(cx).value.trim().to_owned();
        if raw.is_empty() {
            self.push_toast("Paste a DuChinese Cookie header first", cx);
            return;
        }
        self.push_toast("Verifying DuChinese session cookie…", cx);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { duchinese_sign_in_cookie(&raw) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if !app.store.settings.duchinese.enabled {
                    return;
                }
                match res {
                    Ok(msg) => {
                        app.du_show_signin = false;
                        app.du_estimate_paused = None;
                        app.du_estimate_failed.clear();
                        release_duchinese_hold();
                        app.push_toast(msg, cx);
                        app.load_duchinese_catalogue(cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
            });
        })
        .detach();
    }

    pub fn sign_out_duchinese(&mut self, cx: &mut Context<Self>) {
        match duchinese_sign_out() {
            Ok(()) => {
                self.du_entries.clear();
                self.du_estimate_gen = self.du_estimate_gen.wrapping_add(1);
                self.du_estimate_remaining = None;
                self.du_estimate_paused = None;
                self.du_estimate_failed.clear();
                self.push_toast("Signed out of DuChinese", cx);
                cx.notify();
            }
            Err(e) => self.push_toast(format!("Sign-out failed: {e}"), cx),
        }
    }

    /// Best available coverage percentage and source note for a DuChinese title:
    /// full Library stats if already imported and analysed, otherwise the cached/computed
    /// first-chapter (or full-article) fit estimate for the current vocabulary snapshot.
    pub fn du_effective_coverage(
        &self,
        course: &hanstat::duchinese_core::data::Course,
    ) -> Option<(f64, String)> {
        let imported_id = self
            .du_imported_books
            .get(&(course.id, self.du_traditional))
            .or_else(|| {
                self.du_imported_books
                    .get(&(course.id, !self.du_traditional))
            });
        if let Some(bid) = imported_id
            && let Some(row) = self.store.books.iter().find(|b| b.id == *bid)
            && let Some(pct) = row.known_pct
        {
            return Some((pct, "whole book".to_owned()));
        }
        let est = self.du_estimates.get(&course.id)?;
        if !duchinese_estimate_matches(est, &self.du_estimate_key) {
            return None;
        }
        let note = if course.article.is_some() {
            "whole article".to_owned()
        } else {
            format!("ch. {}", est.chapter)
        };
        Some((est.percent, note))
    }

    /// Indices into `self.du_entries` matching the active DuChinese filters and sort order.
    pub fn filtered_du_indices(&self, search_q: &str) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .du_entries
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let lv_ok = self.du_level_filter.is_empty()
                    || self.du_level_filter.iter().any(|lv| {
                        item.level.eq_ignore_ascii_case(lv)
                            || item.course.levels.iter().any(|raw| {
                                hanstat::duchinese_core::data::Level::parse(raw)
                                    .is_some_and(|l| l.label().eq_ignore_ascii_case(lv))
                            })
                    });
                let kind_ok = match self.du_kind_filter {
                    None => true,
                    Some("Story") => item.kind == "Story",
                    Some("Course") => item.kind == "Course" || item.kind == "Collection",
                    Some("Article") => item.kind == "Article" || item.course.article.is_some(),
                    Some(_) => true,
                };
                let q_ok = search_q.is_empty()
                    || item.title.to_lowercase().contains(search_q)
                    || item.course.description.to_lowercase().contains(search_q)
                    || item.level.to_lowercase().contains(search_q)
                    || item.kind.to_lowercase().contains(search_q);
                let imp_ok = !self.du_hide_imported
                    || !self
                        .du_imported_books
                        .contains_key(&(item.course.id, self.du_traditional));
                lv_ok && kind_ok && q_ok && imp_ok
            })
            .map(|(idx, _)| idx)
            .collect();

        match self.du_sort {
            DuSort::BestFit => {
                out.sort_by(|&a, &b| {
                    let ea = &self.du_entries[a];
                    let eb = &self.du_entries[b];
                    let ca = self.du_effective_coverage(&ea.course).map(|(p, _)| p);
                    let cb = self.du_effective_coverage(&eb.course).map(|(p, _)| p);
                    match (ca, cb) {
                        (Some(pa), Some(pb)) => {
                            pb.partial_cmp(&pa).unwrap_or(std::cmp::Ordering::Equal)
                        }
                        (Some(_), None) => std::cmp::Ordering::Less,
                        (None, Some(_)) => std::cmp::Ordering::Greater,
                        (None, None) => std::cmp::Ordering::Equal,
                    }
                    .then_with(|| ea.level_rank.cmp(&eb.level_rank))
                    .then_with(|| ea.title.to_lowercase().cmp(&eb.title.to_lowercase()))
                });
            }
            DuSort::Level => {
                out.sort_by(|&a, &b| {
                    let ea = &self.du_entries[a];
                    let eb = &self.du_entries[b];
                    ea.level_rank
                        .cmp(&eb.level_rank)
                        .then_with(|| ea.title.to_lowercase().cmp(&eb.title.to_lowercase()))
                });
            }
            DuSort::Newest => {
                out.sort_by(|&a, &b| {
                    let ea = &self.du_entries[a];
                    let eb = &self.du_entries[b];
                    eb.course
                        .release_at
                        .as_deref()
                        .unwrap_or("")
                        .cmp(ea.course.release_at.as_deref().unwrap_or(""))
                        .then_with(|| eb.course.id.cmp(&ea.course.id))
                });
            }
            DuSort::Title => {
                out.sort_by(|&a, &b| {
                    self.du_entries[a]
                        .title
                        .to_lowercase()
                        .cmp(&self.du_entries[b].title.to_lowercase())
                });
            }
            DuSort::Chapters => {
                out.sort_by(|&a, &b| {
                    let ea = &self.du_entries[a];
                    let eb = &self.du_entries[b];
                    eb.chapters
                        .cmp(&ea.chapters)
                        .then_with(|| ea.title.to_lowercase().cmp(&eb.title.to_lowercase()))
                });
            }
        }
        out
    }

    /// Recompute cached DuChinese fit estimates locally (zero network) and then
    /// gently fetch first chapters in the background for currently shown rows
    /// (or the entire catalogue when `du_estimate_all` is enabled).
    pub fn refresh_duchinese_estimates(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.duchinese.enabled || self.du_entries.is_empty() {
            self.du_estimate_remaining = None;
            return;
        }
        self.du_estimate_gen = self.du_estimate_gen.wrapping_add(1);
        let est_gen = self.du_estimate_gen;

        let search_q = self.du_search_input.read(cx).value.trim().to_lowercase();
        let shown_indices = self.filtered_du_indices(&search_q);
        let known_snap = self.store.known.clone();
        let settings_snap = self.store.settings.clone();
        let segmenter = self.default_segmenter;
        let traditional = self.du_traditional;
        let fit_all = self.du_estimate_all;
        let signed_in = duchinese_signed_in();

        let library_has_pct: HashSet<u64> = self
            .du_imported_books
            .iter()
            .filter_map(|(&(cid, _), bid)| {
                self.store
                    .books
                    .iter()
                    .find(|b| b.id == *bid && b.known_pct.is_some())
                    .map(|_| cid)
            })
            .collect();

        let all_courses: Vec<hanstat::duchinese_core::data::Course> =
            self.du_entries.iter().map(|e| e.course.clone()).collect();

        // Build prioritized background fetch queue: visible rows first (excluding
        // premium articles so mere scrolling never downloads whole paid articles),
        // then optionally the rest of the catalogue when "Estimate all" is active.
        let mut queue: Vec<hanstat::duchinese_core::data::Course> = Vec::new();
        let mut queued: HashSet<u64> = HashSet::new();
        for idx in shown_indices {
            let c = &self.du_entries[idx].course;
            let premium_article = c.article.as_ref().is_some_and(|a| !a.free);
            if !library_has_pct.contains(&c.id) && !premium_article && queued.insert(c.id) {
                queue.push(c.clone());
                if queue.len() >= self.du_limit {
                    break;
                }
            }
        }
        if fit_all {
            for e in &self.du_entries {
                let c = &e.course;
                let premium_article = c.article.as_ref().is_some_and(|a| !a.free);
                if !library_has_pct.contains(&c.id)
                    && (!premium_article || signed_in)
                    && queued.insert(c.id)
                {
                    queue.push(c.clone());
                }
            }
        }

        cx.spawn(async move |this, cx| {
            // Phase 1: load knowledge, load estimates.json, and recompute any stale
            // entries whose `.crd` is already cached on disk (zero network traffic).
            let (inputs, has_knowledge, disk_estimates) = cx
                .background_executor()
                .spawn(async move {
                    let (inputs, has_knowledge) = build_duchinese_estimate_inputs(
                        &known_snap,
                        &settings_snap,
                        segmenter,
                        traditional,
                    );
                    let mut cache = load_cached_duchinese_estimates();
                    if has_knowledge {
                        let mut changed = false;
                        for course in &all_courses {
                            if cache
                                .get(&course.id)
                                .is_some_and(|e| duchinese_estimate_matches(e, &inputs.key))
                            {
                                continue;
                            }
                            if let Ok(DuEstimateResult::Ready(est)) = estimate_duchinese_course(
                                course,
                                &inputs,
                                cache.get(&course.id),
                                false,
                                true,
                            ) {
                                cache.insert(course.id, est);
                                changed = true;
                            }
                        }
                        if changed {
                            save_cached_duchinese_estimates(&cache);
                        }
                    }
                    (inputs, has_knowledge, cache)
                })
                .await;

            let should_continue = this
                .update(cx, |app, cx| {
                    if app.du_estimate_gen != est_gen {
                        return false;
                    }
                    app.du_estimate_key = inputs.key.clone();
                    app.du_has_knowledge = has_knowledge;
                    app.du_estimates = disk_estimates;
                    if !has_knowledge || app.du_estimate_paused.is_some() {
                        app.du_estimate_remaining = None;
                        cx.notify();
                        return false;
                    }
                    cx.notify();
                    true
                })
                .unwrap_or(false);

            if !should_continue {
                return;
            }

            // Filter queue to courses still missing a current estimate.
            let pending: Vec<hanstat::duchinese_core::data::Course> = this
                .update(cx, |app, _| {
                    queue
                        .into_iter()
                        .filter(|c| {
                            !app.du_estimates
                                .get(&c.id)
                                .is_some_and(|e| duchinese_estimate_matches(e, &inputs.key))
                        })
                        .collect()
                })
                .unwrap_or_default();

            if pending.is_empty() {
                let _ = this.update(cx, |app, cx| {
                    if app.du_estimate_gen == est_gen {
                        app.du_estimate_remaining = None;
                        cx.notify();
                    }
                });
                return;
            }

            let total_pending = pending.len();
            let mut unsaved = 0usize;
            for (pos, course) in pending.into_iter().enumerate() {
                let left = total_pending.saturating_sub(pos);
                let existing = this
                    .update(cx, |app, cx| {
                        let open = app.active_modal == Some(ActiveModal::Catalogues)
                            && app.catalogue_tab == CatalogueTab::DuChinese;
                        if app.du_estimate_gen != est_gen
                            || !app.store.settings.duchinese.enabled
                            || !open
                            || app.du_estimate_paused.is_some()
                        {
                            return None;
                        }
                        if app
                            .du_estimates
                            .get(&course.id)
                            .is_some_and(|e| duchinese_estimate_matches(e, &inputs.key))
                        {
                            return Some(None);
                        }
                        app.du_estimate_remaining = Some(left);
                        cx.notify();
                        Some(Some(app.du_estimates.get(&course.id).cloned()))
                    })
                    .ok()
                    .flatten();

                let Some(maybe_existing) = existing else {
                    break;
                };
                let Some(existing_opt) = maybe_existing else {
                    continue;
                };

                let inputs_c = inputs.clone();
                let course_c = course.clone();
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        estimate_duchinese_course(
                            &course_c,
                            &inputs_c,
                            existing_opt.as_ref(),
                            true,
                            true,
                        )
                    })
                    .await;

                let mut pause_now = false;
                let mut flush_snapshot = None;
                let _ = this.update(cx, |app, cx| {
                    if app.du_estimate_gen != est_gen {
                        pause_now = true;
                        return;
                    }
                    match res {
                        Ok(DuEstimateResult::Ready(est)) => {
                            app.du_estimates.insert(course.id, est);
                            app.du_estimate_failed.remove(&course.id);
                            unsaved += 1;
                            if unsaved >= 5 {
                                flush_snapshot = Some(app.du_estimates.clone());
                                unsaved = 0;
                            }
                            cx.notify();
                        }
                        Ok(DuEstimateResult::Unavailable) => {}
                        Err(e) => {
                            if duchinese_error_pauses_background(&e) {
                                app.du_estimate_paused = Some(e.to_string());
                                app.du_estimate_remaining = None;
                                if unsaved > 0 {
                                    flush_snapshot = Some(app.du_estimates.clone());
                                    unsaved = 0;
                                }
                                pause_now = true;
                                cx.notify();
                            }
                        }
                    }
                });

                if let Some(snap) = flush_snapshot {
                    cx.background_executor()
                        .spawn(async move { save_cached_duchinese_estimates(&snap) })
                        .await;
                }
                if pause_now {
                    break;
                }
            }

            let final_snap = this
                .update(cx, |app, cx| {
                    if app.du_estimate_gen == est_gen {
                        app.du_estimate_remaining = None;
                        cx.notify();
                    }
                    (unsaved > 0).then(|| app.du_estimates.clone())
                })
                .ok()
                .flatten();
            if let Some(snap) = final_snap {
                cx.background_executor()
                    .spawn(async move { save_cached_duchinese_estimates(&snap) })
                    .await;
            }
        })
        .detach();
    }

    /// Estimate vocabulary coverage for a single DuChinese title on demand
    /// (foreground pacing; works for premium articles when signed in).
    pub fn estimate_duchinese_single(
        &mut self,
        course: hanstat::duchinese_core::data::Course,
        cx: &mut Context<Self>,
    ) {
        let cid = course.id;
        if !self.store.settings.duchinese.enabled || !self.du_estimating_ids.insert(cid) {
            return;
        }
        self.du_estimate_failed.remove(&cid);
        release_duchinese_hold();
        let known_snap = self.store.known.clone();
        let settings_snap = self.store.settings.clone();
        let segmenter = self.default_segmenter;
        let traditional = self.du_traditional;
        let existing = self.du_estimates.get(&cid).cloned();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res =
                cx.background_executor()
                    .spawn(async move {
                        let (inputs, has_knowledge) = build_duchinese_estimate_inputs(
                            &known_snap,
                            &settings_snap,
                            segmenter,
                            traditional,
                        );
                        if !has_knowledge {
                            return Err("Set up known words or Anki first to estimate difficulty"
                                .to_owned());
                        }
                        match estimate_duchinese_course(
                            &course,
                            &inputs,
                            existing.as_ref(),
                            true,
                            false,
                        ) {
                            Ok(DuEstimateResult::Ready(est)) => {
                                let mut all = load_cached_duchinese_estimates();
                                all.insert(cid, est.clone());
                                save_cached_duchinese_estimates(&all);
                                Ok((inputs.key, est))
                            }
                            Ok(DuEstimateResult::Unavailable) => {
                                Err("Its text requires a DuChinese subscription".to_owned())
                            }
                            Err(e) => Err(e.to_string()),
                        }
                    })
                    .await;

            let _ = this.update(cx, |app, cx| {
                app.du_estimating_ids.remove(&cid);
                match res {
                    Ok((key, est)) => {
                        app.du_estimate_key = key;
                        app.du_has_knowledge = true;
                        app.du_estimates.insert(cid, est);
                    }
                    Err(msg) => {
                        app.du_estimate_failed.insert(cid, msg.clone());
                        app.push_toast(msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_duchinese_estimate_all(&mut self, cx: &mut Context<Self>) {
        self.du_estimate_all = !self.du_estimate_all;
        self.store.settings.duchinese.fit_all = self.du_estimate_all;
        let _ = self.store.settings.save();
        if self.du_estimate_all {
            self.du_estimate_paused = None;
            release_duchinese_hold();
            self.refresh_duchinese_estimates(cx);
        } else {
            self.du_estimate_gen = self.du_estimate_gen.wrapping_add(1);
            self.du_estimate_remaining = None;
        }
        cx.notify();
    }

    pub fn resume_duchinese_estimates(&mut self, cx: &mut Context<Self>) {
        self.du_estimate_paused = None;
        release_duchinese_hold();
        self.refresh_duchinese_estimates(cx);
        cx.notify();
    }

    pub fn import_duchinese_entry(&mut self, entry: DuEntry, cx: &mut Context<Self>) {
        let edition = (entry.course.id, self.du_traditional);
        if !self.store.settings.duchinese.enabled || self.du_downloading.contains_key(&edition) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.du_downloading.insert(edition, cancel.clone());
        let previous = self.du_imported_books.get(&edition).cloned();
        let trad = self.du_traditional;
        let trans = self.du_translations;
        let audio = self.du_with_audio;
        let title = entry.title.clone();
        let settings = self.store.settings.clone();
        let known = self.store.known.clone();
        let segmenter = self.default_segmenter;
        let had = previous.as_ref().and_then(|old| self.file_of(old));
        self.push_toast(format!("Downloading “{title}”…"), cx);
        cx.spawn(async move |this, cx| {
            let course = entry.course;
            let res = cx
                .background_executor()
                .spawn(async move {
                    let path = import_duchinese_course(&course, trad, trans, audio, &cancel)?;
                    let (full, entry) =
                        analyze_book_full(None, &path, None, segmenter, &settings, &known)?;
                    let input = settings.inputs_for(&full.path, Some(&full.id));
                    let text = had.filter(|_| previous.as_ref() != Some(&full.id));
                    let text = text.and_then(|had| {
                        let new = (full.path.as_path(), input);
                        crate::replace::compare((&had.0, had.1), new).ok()
                    });
                    Ok::<_, String>((entry, previous, text))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.du_downloading.remove(&edition);
                // A download must not replace the current reader or close the catalogue.
                match res.and_then(|(entry, previous, text)| {
                    let id = entry.id.clone();
                    app.store.record_analysed(entry)?;
                    Ok((id, previous, text))
                }) {
                    Ok((id, previous, text)) => {
                        record_manual_book_addition(&id);
                        if let Some(old) = previous
                            && old != id
                        {
                            let how = replace_ui::Replacing {
                                old,
                                text: text.map(Arc::new),
                                was_at: None,
                            };
                            app.replace_edition(how, &id, cx);
                        }
                        app.du_imported_books.insert(edition, id);
                        app.store.rebuild_books_from_history();
                        app.trigger_library_recompute(cx);
                        app.maybe_prompt_new_languages(&[Lang::Zh], cx);
                        app.push_toast(format!("Downloaded “{title}” to the Library"), cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
            });
        })
        .detach();
    }

    pub fn fetch_duchinese_covers_batch(&mut self, cx: &mut Context<Self>) {
        let search_q = self.du_search_input.read(cx).value.trim().to_lowercase();
        let mut to_fetch = Vec::new();
        for idx in self
            .filtered_du_indices(&search_q)
            .into_iter()
            .take(self.du_limit)
        {
            let e = &self.du_entries[idx];
            if !self.du_covers.contains_key(&e.course.id)
                && self.du_covers_pending.insert(e.course.id)
            {
                to_fetch.push(e.course.clone());
                if to_fetch.len() >= 24 {
                    break;
                }
            }
        }
        if to_fetch.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_executor()
                .spawn(async move {
                    let mut out: Vec<(u64, Arc<RenderImage>)> = Vec::new();
                    for course in to_fetch {
                        if let Some(bytes) = fetch_duchinese_cover_bytes(&course)
                            && let Ok(img) = image::load_from_memory(&bytes)
                        {
                            let thumb =
                                img.resize_to_fill(72, 96, image::imageops::FilterType::Triangle);
                            let mut bgra = thumb.to_rgba8();
                            for px in bgra.as_chunks_mut::<4>().0 {
                                px.swap(0, 2);
                            }
                            let frame = image::Frame::new(bgra);
                            out.push((course.id, Arc::new(RenderImage::new(vec![frame]))));
                        }
                    }
                    out
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                for (id, rimg) in decoded {
                    app.du_covers.insert(id, rimg);
                    app.du_covers_pending.remove(&id);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn download_duchinese_audio_for_entry(&mut self, entry: DuEntry, cx: &mut Context<Self>) {
        let cid = entry.course.id;
        if !self.du_audio_downloading.insert(cid) {
            return;
        }
        let trad = self.du_traditional;
        let title = entry.title.clone();
        self.push_toast(format!("Downloading audio for “{title}”…"), cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let course = entry.course;
            let res = cx
                .background_executor()
                .spawn(async move { download_duchinese_missing_audio(&course, trad) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.du_audio_downloading.remove(&cid);
                match res {
                    Ok(0) => app.push_toast(format!("Audio for “{title}” is already cached"), cx),
                    Ok(n) => {
                        app.push_toast(format!("Downloaded {n} audio chapter(s) for “{title}”"), cx)
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn estimate_duru_book_coverage(&mut self, ed: DuruEdition, cx: &mut Context<Self>) {
        let ed_id = ed.id;
        if !self.duru_estimating.insert(ed_id) {
            return;
        }
        let known_snap = self.store.known.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let (anki, _) = crate::stats_engine::load_combined_knowledge(
                        &known_snap,
                        hanstat_reading_core::lang::Lang::Ko,
                    );
                    estimate_duru_coverage(&ed, &anki)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.duru_estimating.remove(&ed_id);
                match res {
                    Ok(est) => {
                        app.duru_estimates.insert(ed_id, est);
                    }
                    Err(e) => app.push_toast(format!("Coverage estimate failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn import_duru_book(&mut self, ed: DuruEdition, cx: &mut Context<Self>) {
        self.push_toast(format!("Downloading “{}”…", ed.title), cx);
        cx.spawn(async move |this, cx| {
            let title = ed.title.to_owned();
            let res = cx
                .background_executor()
                .spawn(async move { download_duru_edition(&ed) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(path) => {
                    app.active_modal = None;
                    match app.open_path_in_reader(&path, Some(&title), true, cx) {
                        Ok(()) => {
                            app.push_toast(format!("Downloaded “{title}”"), cx);
                            app.maybe_prompt_new_languages(&[Lang::Ko], cx);
                        }
                        Err(e) => app.push_toast(e, cx),
                    }
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn check_jjwxc_session_status(&mut self, cx: &mut Context<Self>) {
        if self.jj_checking_session || self.jj_signing_in || self.jj_downloading {
            return;
        }
        self.jj_checking_session = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { check_jjwxc_session() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_checking_session = false;
                app.jj_session_checked = true;
                if let Ok(signed) = res {
                    app.jj_signed_in = signed;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn lookup_jjwxc_novel_id(&mut self, novel_id: String, cx: &mut Context<Self>) {
        self.jj_input.update(cx, |inp, cx| {
            inp.set_value(novel_id);
            cx.notify();
        });
        self.lookup_jjwxc_input(cx);
    }

    pub fn lookup_jjwxc_input(&mut self, cx: &mut Context<Self>) {
        let raw = self.jj_input.read(cx).value.clone();
        let Some(id) = parse_jjwxc_novel_id(&raw) else {
            self.push_toast(
                "Enter a JJWXC novel ID or URL (e.g. onebook.php?novelid=…)",
                cx,
            );
            return;
        };
        if !self.jj_session_checked {
            self.check_jjwxc_session_status(cx);
        }
        self.jj_loading = true;
        self.jj_status_message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fetch_jjwxc_novel(&id) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_loading = false;
                match res {
                    Ok(mut novel) => {
                        app.jj_selected_chapters.clear();
                        if app.jjwxc_library_state(&novel.id).is_none() {
                            novel.saved = None;
                            novel.incomplete.clear();
                        }
                        app.jj_blank_lines = app.jj_blank_lines_new;
                        if let Some(saved) = &novel.saved {
                            app.jj_include_notes = saved.notes;
                            app.jj_blank_lines = saved.blank_lines;
                        }
                        app.push_toast(format!("Found “{}”", novel.title), cx);
                        app.jj_novel = Some(novel);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What was downloaded of a JJWXC novel, if its book is in the Library.
    fn jjwxc_library_state(&self, id: &str) -> Option<hanstat::jjwxc_core::store::BookState> {
        hanstat::jjwxc_core::store::Store::new()
            .state(id)
            .filter(|st| {
                self.store.books.iter().any(|b| {
                    b.id == st.book_id
                        || hanstat::duchinese_core::store::same_file(&b.path, &st.path)
                })
            })
    }

    pub fn download_jjwxc_selected(&mut self, cx: &mut Context<Self>) {
        if self.jj_downloading || self.jj_signing_in {
            return;
        }
        let Some(preview) = self.jj_novel.clone() else {
            return;
        };
        let selected: Vec<u32> = self.jj_selected_chapters.iter().copied().collect();
        let notes = self.jj_include_notes;
        let blank_lines = self.jj_blank_lines;
        let previous = self.jjwxc_library_state(&preview.id);
        let notes_changed = previous.as_ref().is_some_and(|p| p.notes != notes);
        let blank_lines_changed = previous
            .as_ref()
            .is_some_and(|p| p.blank_lines != blank_lines);
        let again = previous.as_ref().map_or_else(Vec::new, |p| {
            let adding = !selected.is_empty();
            p.fetch_again(
                &preview.incomplete,
                &preview.novel,
                adding,
                notes,
                blank_lines,
            )
        });
        if selected.is_empty() && !notes_changed && !blank_lines_changed && again.is_empty() {
            self.push_toast("Select at least one chapter to download", cx);
            return;
        }
        let needs_vip = selected.iter().chain(&again).any(|num| {
            preview
                .novel
                .chapters
                .iter()
                .any(|c| c.number == *num && c.vip)
        });
        if needs_vip && !self.jj_signed_in {
            self.push_toast("Sign in to JJWXC first to download VIP chapters", cx);
            return;
        }

        let stop = self.jj_download_stop.clone();
        stop.store(false, std::sync::atomic::Ordering::Relaxed);
        self.jj_downloading = true;
        self.jj_status_message = None;
        let total = selected.len() + again.len();
        self.jj_download_progress = Some((0, total, "Preparing download…".to_owned()));
        cx.notify();

        enum JjDlMsg {
            Progress(usize, usize, String),
            Done(JjwxcDownloadOutcome),
        }

        let (tx, rx) = std::sync::mpsc::channel::<JjDlMsg>();
        let novel_for_bg = preview.novel.clone();
        let novel_id = preview.id.clone();
        let title = preview.title.clone();
        std::thread::Builder::new()
            .name("jjwxc-dl".into())
            .spawn(move || {
                let outcome = download_jjwxc_chapters(
                    &novel_for_bg,
                    &selected,
                    previous.as_ref(),
                    notes,
                    blank_lines,
                    &stop,
                    |done, total, label| {
                        let _ = tx.send(JjDlMsg::Progress(done, total, label));
                    },
                );
                let _ = tx.send(JjDlMsg::Done(outcome));
            })
            .expect("spawn jjwxc download thread");

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(80))
                    .await;
                let mut progress: Option<(usize, usize, String)> = None;
                let mut done: Option<JjwxcDownloadOutcome> = None;
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(JjDlMsg::Progress(d, t, l)) => progress = Some((d, t, l)),
                        Ok(JjDlMsg::Done(o)) => {
                            done = Some(o);
                            break;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if let Some(p) = progress {
                    let _ = this.update(cx, |app, cx| {
                        app.jj_download_progress = Some(p);
                        cx.notify();
                    });
                }
                if let Some(outcome) = done {
                    let _ = this.update(cx, |app, cx| {
                        app.jj_downloading = false;
                        app.jj_download_progress = None;
                        if outcome.signed_out {
                            app.jj_signed_in = false;
                        }
                        let store = hanstat::jjwxc_core::store::Store::new();
                        if let Some(st) = store.state(&novel_id) {
                            for ch in &st.chapters {
                                app.jj_selected_chapters.remove(ch);
                            }
                            if let Some(cur) = app.jj_novel.as_mut()
                                && cur.id == novel_id
                            {
                                cur.incomplete = store.incomplete(&st, &cur.novel);
                                cur.saved_chapters = st.chapters.clone();
                                cur.saved = Some(st);
                            }
                        }
                        app.jj_status_message = Some((outcome.message.clone(), outcome.problem));
                        app.push_toast(outcome.message.clone(), cx);
                        if let Some(path) = outcome.path {
                            if let (Some(new_id), Some(before)) =
                                (outcome.book_id.as_deref(), &outcome.before)
                            {
                                let open = app.store.open_book.as_ref();
                                if open.is_some_and(|b| b.id == before.id) {
                                    app.flush_reading_session();
                                    app.store.open_book = None;
                                }
                                let spine = crate::replace::Moved::Chapters(&before.spine);
                                app.move_book(&before.id, new_id, spine);
                                crate::store::move_with_text(new_id, &before.moves);
                                app.bookmarks = crate::reader_state::BookmarksStore::load();
                            }
                            let nav = !outcome.problem;
                            match app.open_path_in_reader(&path, Some(&title), nav, cx) {
                                Ok(()) => {
                                    if nav {
                                        app.active_modal = None;
                                    }
                                    app.maybe_prompt_new_languages(&[Lang::Zh], cx);
                                }
                                Err(e) => app.push_toast(e, cx),
                            }
                        }
                        cx.notify();
                    });
                    break;
                }
                if disconnected {
                    let _ = this.update(cx, |app, cx| {
                        app.jj_downloading = false;
                        app.jj_download_progress = None;
                        cx.notify();
                    });
                    break;
                }
            }
        })
        .detach();
    }

    pub fn cancel_jjwxc_download(&mut self, cx: &mut Context<Self>) {
        self.jj_download_stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        cx.notify();
    }

    pub fn launch_jjwxc_vip_signin(&mut self, cx: &mut Context<Self>) {
        if self.jj_signing_in || self.jj_downloading {
            return;
        }
        if let Some(tx) = self.jj_auth_tx.take() {
            let _ = tx.send(JjwxcAuthCmd::Close);
        }
        self.jj_code_prompt = None;
        self.jj_show_signin = false;
        self.jj_signing_in = true;
        self.jj_status_message = None;
        self.push_toast("Opening JJWXC sign-in window…", cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { open_jjwxc_signin_webview() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_signing_in = false;
                app.jj_session_checked = true;
                match res {
                    Ok(true) => {
                        app.jj_signed_in = true;
                        app.push_toast("Signed in to JJWXC — VIP chapters unlocked", cx);
                    }
                    Ok(false) => {
                        app.jj_signed_in = false;
                        app.push_toast("JJWXC sign-in was not completed", cx);
                    }
                    Err(e) => app.push_toast(format!("JJWXC sign-in: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn submit_jjwxc_native_signin(&mut self, cx: &mut Context<Self>) {
        if self.jj_signing_in || self.jj_downloading {
            return;
        }
        let email = self.jj_email_input.read(cx).value.trim().to_owned();
        let password = self.jj_password_input.read(cx).value.clone();
        if email.is_empty() || password.is_empty() {
            self.push_toast("Enter your JJWXC username/email and password", cx);
            return;
        }
        if let Some(tx) = self.jj_auth_tx.take() {
            let _ = tx.send(JjwxcAuthCmd::Close);
        }
        self.jj_signing_in = true;
        self.jj_code_prompt = None;
        self.jj_status_message = Some(("Signing in to JJWXC…".to_owned(), false));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (outcome, tx_opt) = cx
                .background_executor()
                .spawn(async move { start_jjwxc_native_signin(email, password) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_signing_in = false;
                app.jj_session_checked = true;
                match outcome {
                    JjwxcNativeAuthOutcome::Success => {
                        app.jj_signed_in = true;
                        app.jj_show_signin = false;
                        app.jj_code_prompt = None;
                        app.jj_status_message = None;
                        app.jj_password_input.update(cx, |inp, cx| {
                            inp.set_value("");
                            cx.notify();
                        });
                        app.push_toast("Signed in to JJWXC — VIP chapters unlocked", cx);
                    }
                    JjwxcNativeAuthOutcome::CodeRequired {
                        target,
                        via_phone,
                        error,
                    } => {
                        app.jj_countdown = 0;
                        if let Some(tx) = tx_opt.clone() {
                            cx.spawn(async move |this, cx| {
                                let (reply, updates) =
                                    std::sync::mpsc::channel::<(u64, Option<String>)>();
                                loop {
                                    cx.background_executor()
                                        .timer(Duration::from_millis(750))
                                        .await;
                                    let Ok(active) = this.update(cx, |app, cx| {
                                        app.jj_code_prompt.as_ref()?;
                                        for (seconds, alert) in updates.try_iter() {
                                            if app.jj_countdown != seconds {
                                                app.jj_countdown = seconds;
                                                cx.notify();
                                            }
                                            if let Some(msg) = alert {
                                                let failed = !msg.contains("成功");
                                                app.jj_status_message = Some((msg, failed));
                                                cx.notify();
                                            }
                                        }
                                        Some(!app.jj_signing_in)
                                    }) else {
                                        break;
                                    };
                                    match active {
                                        None => break,
                                        Some(false) => continue,
                                        Some(true) => {}
                                    }
                                    if tx.send(JjwxcAuthCmd::CodeStatus(reply.clone())).is_err() {
                                        break;
                                    }
                                }
                            })
                            .detach();
                        }
                        app.jj_auth_tx = tx_opt;
                        app.jj_code_prompt = Some((target, via_phone, error));
                        app.jj_status_message = None;
                    }
                    JjwxcNativeAuthOutcome::Failed(msg) => {
                        app.jj_status_message = Some((msg.clone(), true));
                        app.push_toast(msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn send_jjwxc_device_code(&mut self, cx: &mut Context<Self>) {
        if self.jj_countdown > 0 || self.jj_signing_in {
            return;
        }
        let Some(tx) = self.jj_auth_tx.clone() else {
            return;
        };
        self.jj_signing_in = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let (rtx, rrx) = std::sync::mpsc::channel();
                    tx.send(JjwxcAuthCmd::SendCode(rtx))
                        .map_err(|_| "JJWXC verification session closed".to_owned())?;
                    rrx.recv()
                        .map_err(|_| "JJWXC verification session closed".to_owned())?
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_signing_in = false;
                match res {
                    Ok(msg) => {
                        app.jj_status_message = Some((msg.clone(), false));
                        app.push_toast(msg, cx);
                    }
                    Err(e) => {
                        app.jj_status_message = Some((e.clone(), true));
                        app.push_toast(e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn verify_jjwxc_device_code(&mut self, cx: &mut Context<Self>) {
        let Some(tx) = self.jj_auth_tx.clone() else {
            return;
        };
        let code = self.jj_code_input.read(cx).value.trim().to_owned();
        if code.is_empty() {
            self.push_toast("Enter the verification code from JJWXC", cx);
            return;
        }
        self.jj_signing_in = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let (rtx, rrx) = std::sync::mpsc::channel();
                    if tx
                        .send(JjwxcAuthCmd::VerifyCode { code, reply: rtx })
                        .is_err()
                    {
                        return JjwxcNativeAuthOutcome::Failed(
                            "JJWXC verification session closed".to_owned(),
                        );
                    }
                    rrx.recv().unwrap_or_else(|_| {
                        JjwxcNativeAuthOutcome::Failed(
                            "JJWXC verification session closed".to_owned(),
                        )
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_signing_in = false;
                match outcome {
                    JjwxcNativeAuthOutcome::Success => {
                        app.jj_signed_in = true;
                        app.jj_show_signin = false;
                        app.jj_code_prompt = None;
                        app.jj_auth_tx = None;
                        app.jj_status_message = None;
                        app.jj_code_input.update(cx, |inp, cx| {
                            inp.set_value("");
                            cx.notify();
                        });
                        app.jj_password_input.update(cx, |inp, cx| {
                            inp.set_value("");
                            cx.notify();
                        });
                        app.push_toast("Verified & signed in to JJWXC!", cx);
                    }
                    JjwxcNativeAuthOutcome::CodeRequired {
                        target,
                        via_phone,
                        error,
                    } => {
                        app.jj_code_prompt = Some((
                            target,
                            via_phone,
                            error.or_else(|| {
                                Some(
                                    "JJWXC didn’t accept that code. Check it or send a new one."
                                        .to_owned(),
                                )
                            }),
                        ));
                    }
                    JjwxcNativeAuthOutcome::Failed(msg) => {
                        app.jj_status_message = Some((msg.clone(), true));
                        app.push_toast(msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn cancel_jjwxc_native_signin(&mut self, cx: &mut Context<Self>) {
        if let Some(tx) = self.jj_auth_tx.take() {
            let _ = tx.send(JjwxcAuthCmd::Close);
        }
        self.jj_show_signin = false;
        self.jj_code_prompt = None;
        cx.notify();
    }

    pub fn sign_out_jjwxc_account(&mut self, cx: &mut Context<Self>) {
        if self.jj_signing_in || self.jj_downloading {
            return;
        }
        self.jj_signing_in = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move { sign_out_jjwxc() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_signing_in = false;
                app.jj_signed_in = false;
                app.jj_session_checked = true;
                if let Some(novel) = &app.jj_novel {
                    let vip_nums: HashSet<u32> = novel
                        .novel
                        .chapters
                        .iter()
                        .filter(|c| c.vip)
                        .map(|c| c.number)
                        .collect();
                    app.jj_selected_chapters.retain(|n| !vip_nums.contains(n));
                }
                app.push_toast("Signed out of JJWXC", cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn check_gongzicp_session_status(&mut self, cx: &mut Context<Self>) {
        if self.cp_checking_session || self.cp_signing_in || self.cp_downloading {
            return;
        }
        self.cp_checking_session = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { check_gongzicp_session() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.cp_checking_session = false;
                app.cp_session_checked = true;
                if let Ok(nick) = res {
                    app.cp_signed_in = nick.is_some();
                    app.cp_nickname = nick.unwrap_or_default();
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn lookup_gongzicp_novel_id(&mut self, novel_id: String, cx: &mut Context<Self>) {
        self.cp_input.update(cx, |inp, cx| {
            inp.set_value(novel_id);
            cx.notify();
        });
        self.lookup_gongzicp_input(cx);
    }

    pub fn lookup_gongzicp_input(&mut self, cx: &mut Context<Self>) {
        let raw = self.cp_input.read(cx).value.clone();
        let Some(id) = parse_gongzicp_novel_id(&raw) else {
            self.push_toast(
                "Enter a Gongzicp novel URL or CP ID (e.g. gongzicp.com/novel-273600.html)",
                cx,
            );
            return;
        };
        if !self.cp_session_checked {
            self.check_gongzicp_session_status(cx);
        }
        self.cp_loading = true;
        self.cp_status_message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fetch_gongzicp_novel(&id) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.cp_loading = false;
                match res {
                    Ok(mut novel) => {
                        app.cp_selected_chapters.clear();
                        if app.gongzicp_library_state(&novel.id).is_none() {
                            novel.saved = None;
                        }
                        app.cp_blank_lines = app.cp_blank_lines_new;
                        if let Some(saved) = &novel.saved {
                            app.cp_include_notes = saved.notes;
                            app.cp_blank_lines = saved.blank_lines;
                        }
                        app.push_toast(format!("Found “{}”", novel.title), cx);
                        app.cp_novel = Some(novel);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What was downloaded of a Gongzicp novel, if its book is in the Library.
    fn gongzicp_library_state(&self, id: &str) -> Option<hanstat::gongzicp_core::store::BookState> {
        hanstat::gongzicp_core::store::Store::new()
            .state(id)
            .filter(|st| {
                self.store.books.iter().any(|b| {
                    b.id == st.book_id
                        || hanstat::duchinese_core::store::same_file(&b.path, &st.path)
                })
            })
    }

    pub fn download_gongzicp_selected(&mut self, cx: &mut Context<Self>) {
        if self.cp_downloading || self.cp_signing_in {
            return;
        }
        let Some(preview) = self.cp_novel.clone() else {
            return;
        };
        let selected: Vec<u64> = self.cp_selected_chapters.iter().copied().collect();
        let notes = self.cp_include_notes;
        let blank_lines = self.cp_blank_lines;
        let previous = self.gongzicp_library_state(&preview.id);
        let notes_changed = previous.as_ref().is_some_and(|p| p.notes != notes);
        let blank_lines_changed = previous
            .as_ref()
            .is_some_and(|p| p.blank_lines != blank_lines);
        if selected.is_empty() && !notes_changed && !blank_lines_changed {
            self.push_toast("Select at least one chapter to download", cx);
            return;
        }
        let needs_vip = selected.iter().any(|cid| {
            preview
                .novel
                .chapters
                .iter()
                .any(|c| c.cid == *cid && c.vip)
        });
        if needs_vip && !self.cp_signed_in {
            self.push_toast("Sign in to Gongzicp first to download VIP chapters", cx);
            return;
        }

        let stop = self.cp_download_stop.clone();
        stop.store(false, std::sync::atomic::Ordering::Relaxed);
        self.cp_downloading = true;
        self.cp_status_message = None;
        let total = selected.len();
        self.cp_download_progress = Some((0, total, "Preparing download…".to_owned()));
        cx.notify();

        enum CpDlMsg {
            Progress(usize, usize, String),
            Done(GongzicpDownloadOutcome),
        }

        let (tx, rx) = std::sync::mpsc::channel::<CpDlMsg>();
        let novel_for_bg = preview.novel.clone();
        let novel_id = preview.id.clone();
        let title = preview.title.clone();
        std::thread::Builder::new()
            .name("gongzicp-dl".into())
            .spawn(move || {
                let outcome = download_gongzicp_chapters(
                    &novel_for_bg,
                    &selected,
                    previous.as_ref(),
                    notes,
                    blank_lines,
                    &stop,
                    |done, total, label| {
                        let _ = tx.send(CpDlMsg::Progress(done, total, label));
                    },
                );
                let _ = tx.send(CpDlMsg::Done(outcome));
            })
            .expect("spawn gongzicp download thread");

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(80))
                    .await;
                let mut progress: Option<(usize, usize, String)> = None;
                let mut done: Option<GongzicpDownloadOutcome> = None;
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(CpDlMsg::Progress(d, t, l)) => progress = Some((d, t, l)),
                        Ok(CpDlMsg::Done(o)) => {
                            done = Some(o);
                            break;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if let Some(p) = progress {
                    let _ = this.update(cx, |app, cx| {
                        app.cp_download_progress = Some(p);
                        cx.notify();
                    });
                }
                if let Some(outcome) = done {
                    let _ = this.update(cx, |app, cx| {
                        app.cp_downloading = false;
                        app.cp_download_progress = None;
                        if outcome.signed_out {
                            app.cp_signed_in = false;
                            app.cp_nickname.clear();
                        }
                        let store = hanstat::gongzicp_core::store::Store::new();
                        if let Some(st) = store.state(&novel_id) {
                            for cid in &st.chapters {
                                app.cp_selected_chapters.remove(cid);
                            }
                            if let Some(cur) = app.cp_novel.as_mut()
                                && cur.id == novel_id
                            {
                                cur.saved_chapters = st.chapters.clone();
                                cur.saved = Some(st);
                            }
                        }
                        app.cp_status_message = Some((outcome.message.clone(), outcome.problem));
                        app.push_toast(outcome.message.clone(), cx);
                        if let Some(path) = outcome.path {
                            if let (Some(new_id), Some(before)) =
                                (outcome.book_id.as_deref(), &outcome.before)
                            {
                                let open = app.store.open_book.as_ref();
                                if open.is_some_and(|b| b.id == before.id) {
                                    app.flush_reading_session();
                                    app.store.open_book = None;
                                }
                                let spine = crate::replace::Moved::Chapters(&before.spine);
                                app.move_book(&before.id, new_id, spine);
                                crate::store::move_with_text(new_id, &before.moves);
                                app.bookmarks = crate::reader_state::BookmarksStore::load();
                            }
                            let nav = !outcome.problem;
                            match app.open_path_in_reader(&path, Some(&title), nav, cx) {
                                Ok(()) => {
                                    if nav {
                                        app.active_modal = None;
                                    }
                                    app.maybe_prompt_new_languages(&[Lang::Zh], cx);
                                }
                                Err(e) => app.push_toast(e, cx),
                            }
                        }
                        cx.notify();
                    });
                    break;
                }
                if disconnected {
                    let _ = this.update(cx, |app, cx| {
                        app.cp_downloading = false;
                        app.cp_download_progress = None;
                        cx.notify();
                    });
                    break;
                }
            }
        })
        .detach();
    }

    pub fn cancel_gongzicp_download(&mut self, cx: &mut Context<Self>) {
        self.cp_download_stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        cx.notify();
    }

    pub fn launch_gongzicp_signin(&mut self, cx: &mut Context<Self>) {
        if self.cp_signing_in || self.cp_downloading {
            return;
        }
        self.cp_signing_in = true;
        self.cp_status_message = None;
        self.push_toast("Opening Gongzicp sign-in window (WeChat QR / email)…", cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { open_gongzicp_signin_webview() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.cp_signing_in = false;
                app.cp_session_checked = true;
                match res {
                    Ok(Some(nick)) => {
                        app.cp_signed_in = true;
                        app.cp_nickname = nick.clone();
                        let who = if nick.is_empty() {
                            String::new()
                        } else {
                            format!(" as {nick}")
                        };
                        app.push_toast(
                            format!("Signed in to Gongzicp{who} — owned VIP chapters unlocked"),
                            cx,
                        );
                        // Refresh the open novel so `is_sub` owned badges update right away.
                        if let Some(cur) = app.cp_novel.as_ref().map(|n| n.id.clone()) {
                            app.lookup_gongzicp_novel_id(cur, cx);
                        }
                    }
                    Ok(None) => {
                        app.push_toast("Gongzicp sign-in was not completed", cx);
                    }
                    Err(e) => app.push_toast(format!("Gongzicp sign-in: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sign_out_gongzicp_account(&mut self, cx: &mut Context<Self>) {
        if self.cp_signing_in || self.cp_downloading {
            return;
        }
        self.cp_signing_in = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move { sign_out_gongzicp() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.cp_signing_in = false;
                app.cp_signed_in = false;
                app.cp_nickname.clear();
                app.cp_session_checked = true;
                if let Some(novel) = &app.cp_novel {
                    let vip_cids: HashSet<u64> = novel
                        .novel
                        .chapters
                        .iter()
                        .filter(|c| c.vip)
                        .map(|c| c.cid)
                        .collect();
                    app.cp_selected_chapters
                        .retain(|cid| !vip_cids.contains(cid));
                }
                app.push_toast("Signed out of Gongzicp", cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn check_myrics_session_status(&mut self, cx: &mut Context<Self>) {
        if self.my_checking_session || self.my_signing_in || self.my_downloading {
            return;
        }
        self.my_checking_session = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { check_myrics_session() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.my_checking_session = false;
                app.my_session_checked = true;
                if let Ok(email) = res {
                    app.my_signed_in = email.is_some();
                    app.my_email = email.unwrap_or_default();
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn lookup_myrics_novel_id(&mut self, novel_id: String, cx: &mut Context<Self>) {
        self.my_input.update(cx, |inp, cx| {
            inp.set_value(novel_id);
            cx.notify();
        });
        self.lookup_myrics_input(cx);
    }

    pub fn lookup_myrics_input(&mut self, cx: &mut Context<Self>) {
        if self.my_loading || self.my_downloading {
            return;
        }
        let raw = self.my_input.read(cx).value.clone();
        let Some(id) = parse_myrics_novel_id(&raw) else {
            self.push_toast(
                "Enter a Myrics novel URL or ID (e.g. myrics.com/novels/5881)",
                cx,
            );
            return;
        };
        if !self.my_session_checked {
            self.check_myrics_session_status(cx);
        }
        self.my_loading = true;
        self.my_loading_page = None;
        self.my_status_message = None;
        cx.notify();

        enum MyLookupMsg {
            Page(u32, u32),
            Done(Box<Result<MyricsNovelPreview, String>>),
        }

        let (tx, rx) = std::sync::mpsc::channel::<MyLookupMsg>();
        std::thread::Builder::new()
            .name("myrics-lookup".into())
            .spawn(move || {
                let res = fetch_myrics_novel(&id, |page, total| {
                    let _ = tx.send(MyLookupMsg::Page(page, total));
                });
                let _ = tx.send(MyLookupMsg::Done(Box::new(res)));
            })
            .expect("spawn myrics lookup thread");

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(60))
                    .await;
                let mut page_update: Option<(u32, u32)> = None;
                let mut done: Option<Result<MyricsNovelPreview, String>> = None;
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(MyLookupMsg::Page(p, t)) => page_update = Some((p, t)),
                        Ok(MyLookupMsg::Done(r)) => {
                            done = Some(*r);
                            break;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if let Some(p) = page_update {
                    let _ = this.update(cx, |app, cx| {
                        app.my_loading_page = Some(p);
                        cx.notify();
                    });
                }
                if let Some(res) = done {
                    let _ = this.update(cx, |app, cx| {
                        app.my_loading = false;
                        app.my_loading_page = None;
                        match res {
                            Ok(mut novel) => {
                                app.my_selected_chapters.clear();
                                if app.myrics_library_state(&novel.id).is_none() {
                                    novel.saved = None;
                                }
                                app.my_blank_lines = app.my_blank_lines_new;
                                if let Some(saved) = &novel.saved {
                                    app.my_blank_lines = saved.blank_lines;
                                }
                                app.push_toast(format!("Found “{}”", novel.title), cx);
                                app.my_novel = Some(novel);
                            }
                            Err(e) => app.push_toast(e, cx),
                        }
                        cx.notify();
                    });
                    break;
                }
                if disconnected {
                    let _ = this.update(cx, |app, cx| {
                        app.my_loading = false;
                        app.my_loading_page = None;
                        cx.notify();
                    });
                    break;
                }
            }
        })
        .detach();
    }

    /// What was downloaded of a Myrics novel, if its book is in the Library.
    fn myrics_library_state(&self, id: &str) -> Option<hanstat::myrics_core::store::BookState> {
        hanstat::myrics_core::store::Store::new()
            .state(id)
            .filter(|st| {
                self.store.books.iter().any(|b| {
                    b.id == st.book_id
                        || hanstat::duchinese_core::store::same_file(&b.path, &st.path)
                })
            })
    }

    pub fn download_myrics_selected(&mut self, cx: &mut Context<Self>) {
        if self.my_downloading || self.my_signing_in {
            return;
        }
        let Some(preview) = self.my_novel.clone() else {
            return;
        };
        let selected: Vec<u64> = self.my_selected_chapters.iter().copied().collect();
        let blank_lines = self.my_blank_lines;
        let previous = self.myrics_library_state(&preview.id);
        let blank_lines_changed = previous
            .as_ref()
            .is_some_and(|p| p.blank_lines != blank_lines);
        if selected.is_empty() && !blank_lines_changed {
            self.push_toast("Select at least one chapter to download", cx);
            return;
        }
        let needs_auth = selected.iter().any(|cid| {
            preview
                .novel
                .chapters
                .iter()
                .any(|c| c.cid == *cid && (c.vip || c.adult))
        });
        if needs_auth && !self.my_signed_in {
            self.push_toast(
                "Sign in to Myrics first to download paid or 18+ chapters",
                cx,
            );
            return;
        }

        let stop = self.my_download_stop.clone();
        stop.store(false, std::sync::atomic::Ordering::Relaxed);
        self.my_downloading = true;
        self.my_status_message = None;
        let total = selected.len();
        self.my_download_progress = Some((0, total, "Preparing download…".to_owned()));
        cx.notify();

        enum MyDlMsg {
            Progress(usize, usize, String),
            Done(MyricsDownloadOutcome),
        }

        let (tx, rx) = std::sync::mpsc::channel::<MyDlMsg>();
        let novel_for_bg = preview.novel.clone();
        let novel_id = preview.id.clone();
        let title = preview.title.clone();
        std::thread::Builder::new()
            .name("myrics-dl".into())
            .spawn(move || {
                let outcome = download_myrics_chapters(
                    &novel_for_bg,
                    &selected,
                    previous.as_ref(),
                    blank_lines,
                    &stop,
                    |done, total, label| {
                        let _ = tx.send(MyDlMsg::Progress(done, total, label));
                    },
                );
                let _ = tx.send(MyDlMsg::Done(outcome));
            })
            .expect("spawn myrics download thread");

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(80))
                    .await;
                let mut progress: Option<(usize, usize, String)> = None;
                let mut done: Option<MyricsDownloadOutcome> = None;
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(MyDlMsg::Progress(d, t, l)) => progress = Some((d, t, l)),
                        Ok(MyDlMsg::Done(o)) => {
                            done = Some(o);
                            break;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if let Some(p) = progress {
                    let _ = this.update(cx, |app, cx| {
                        app.my_download_progress = Some(p);
                        cx.notify();
                    });
                }
                if let Some(outcome) = done {
                    let _ = this.update(cx, |app, cx| {
                        app.my_downloading = false;
                        app.my_download_progress = None;
                        if outcome.signed_out {
                            app.my_signed_in = false;
                            app.my_email.clear();
                        }
                        let store = hanstat::myrics_core::store::Store::new();
                        if let Some(st) = store.state(&novel_id) {
                            for cid in &st.chapters {
                                app.my_selected_chapters.remove(cid);
                            }
                            if let Some(cur) = app.my_novel.as_mut()
                                && cur.id == novel_id
                            {
                                cur.saved_chapters = st.chapters.clone();
                                cur.saved = Some(st);
                            }
                        }
                        app.my_status_message = Some((outcome.message.clone(), outcome.problem));
                        app.push_toast(outcome.message.clone(), cx);
                        if let Some(path) = outcome.path {
                            if let (Some(new_id), Some(before)) =
                                (outcome.book_id.as_deref(), &outcome.before)
                            {
                                let open = app.store.open_book.as_ref();
                                if open.is_some_and(|b| b.id == before.id) {
                                    app.flush_reading_session();
                                    app.store.open_book = None;
                                }
                                let spine = crate::replace::Moved::Chapters(&before.spine);
                                app.move_book(&before.id, new_id, spine);
                                crate::store::move_with_text(new_id, &before.moves);
                                app.bookmarks = crate::reader_state::BookmarksStore::load();
                            }
                            let nav = !outcome.problem;
                            match app.open_path_in_reader(&path, Some(&title), nav, cx) {
                                Ok(()) => {
                                    if nav {
                                        app.active_modal = None;
                                    }
                                    app.maybe_prompt_new_languages(&[Lang::Zh], cx);
                                }
                                Err(e) => app.push_toast(e, cx),
                            }
                        }
                        cx.notify();
                    });
                    break;
                }
                if disconnected {
                    let _ = this.update(cx, |app, cx| {
                        app.my_downloading = false;
                        app.my_download_progress = None;
                        cx.notify();
                    });
                    break;
                }
            }
        })
        .detach();
    }

    pub fn cancel_myrics_download(&mut self, cx: &mut Context<Self>) {
        self.my_download_stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        cx.notify();
    }

    pub fn sign_in_myrics_email_action(&mut self, cx: &mut Context<Self>) {
        if self.my_signing_in || self.my_downloading {
            return;
        }
        let email = self.my_email_input.read(cx).value.trim().to_owned();
        let password = self.my_password_input.read(cx).value.clone();
        if email.is_empty() || password.is_empty() {
            self.push_toast("Enter both your Myrics email and password", cx);
            return;
        }
        self.my_signing_in = true;
        self.my_status_message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { sign_in_myrics_email(&email, &password) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.my_signing_in = false;
                app.my_session_checked = true;
                match res {
                    Ok(signed_email) => {
                        app.my_signed_in = true;
                        app.my_email = signed_email.clone();
                        app.my_show_signin = false;
                        app.my_cookie_open = false;
                        app.my_password_input.update(cx, |inp, cx| {
                            inp.set_value(String::new());
                            cx.notify();
                        });
                        app.push_toast(
                            format!("Signed in to Myrics as {signed_email} — owned paid & 18+ chapters unlocked"),
                            cx,
                        );
                        // Refresh the open novel so `had_paid` ownership badges update immediately.
                        if let Some(cur) = app.my_novel.as_ref().map(|n| n.id.clone()) {
                            app.lookup_myrics_novel_id(cur, cx);
                        }
                    }
                    Err(e) => {
                        app.my_status_message = Some((e.clone(), true));
                        app.push_toast(format!("Myrics sign-in: {e}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sign_in_myrics_cookie_action(&mut self, cx: &mut Context<Self>) {
        if self.my_signing_in || self.my_downloading {
            return;
        }
        let raw = self.my_cookie_input.read(cx).value.trim().to_owned();
        if raw.is_empty() {
            self.push_toast("Paste a Myrics sessionid cookie first", cx);
            return;
        }
        self.my_signing_in = true;
        self.my_status_message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { sign_in_myrics_cookie(&raw) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.my_signing_in = false;
                app.my_session_checked = true;
                match res {
                    Ok(email) => {
                        app.my_signed_in = true;
                        app.my_email = email;
                        app.my_show_signin = false;
                        app.my_cookie_open = false;
                        app.my_cookie_input.update(cx, |inp, cx| {
                            inp.set_value(String::new());
                            cx.notify();
                        });
                        app.push_toast("Myrics session cookie verified and saved", cx);
                        if let Some(cur) = app.my_novel.as_ref().map(|n| n.id.clone()) {
                            app.lookup_myrics_novel_id(cur, cx);
                        }
                    }
                    Err(e) => {
                        app.my_status_message = Some((e.clone(), true));
                        app.push_toast(format!("Myrics cookie sign-in: {e}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sign_out_myrics_account(&mut self, cx: &mut Context<Self>) {
        if self.my_signing_in || self.my_downloading {
            return;
        }
        self.my_signing_in = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move { sign_out_myrics() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.my_signing_in = false;
                app.my_signed_in = false;
                app.my_email.clear();
                app.my_session_checked = true;
                if let Some(novel) = &app.my_novel {
                    let restricted_cids: HashSet<u64> = novel
                        .novel
                        .chapters
                        .iter()
                        .filter(|c| c.vip || c.adult)
                        .map(|c| c.cid)
                        .collect();
                    app.my_selected_chapters
                        .retain(|cid| !restricted_cids.contains(cid));
                }
                app.push_toast("Signed out of Myrics", cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn import_duru_batch(&mut self, cx: &mut Context<Self>) {
        let ids: HashSet<u16> = self.duru_selected.clone();
        if ids.is_empty() {
            return;
        }
        let editions: Vec<DuruEdition> = crate::catalogues_backend::duru_catalogue()
            .into_iter()
            .filter(|e| ids.contains(&e.id))
            .collect();
        let count = editions.len();
        self.duru_selected.clear();
        self.push_toast(format!("Downloading {count} 두루책방 books…"), cx);
        cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    let mut paths = Vec::new();
                    for ed in editions {
                        if let Ok(p) = download_duru_edition(&ed) {
                            paths.push((ed.title.to_owned(), p));
                        }
                    }
                    paths
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let mut paths: Vec<std::path::PathBuf> =
                    results.into_iter().map(|(_, p)| p).collect();
                let n = paths.len();
                if n == 0 {
                    app.push_toast("Could not download selected 두루책방 books", cx);
                } else {
                    let first = paths.remove(0);
                    let _ = app.open_path_in_reader(&first, None, false, cx);
                    if !paths.is_empty() {
                        app.enqueue_import_paths(paths, cx);
                    } else {
                        app.maybe_prompt_new_languages(&[Lang::Ko], cx);
                    }
                    app.push_toast(format!("Downloaded {n} 두루책방 book(s) — analysing…"), cx);
                }
            });
        })
        .detach();
    }
}
