//! Reading sessions.

use super::*;

impl YeduApp {
    pub fn theme(&self) -> YeduTheme {
        YeduTheme::for_app(self.store.settings.theme, self.system_dark)
            .with_scale(self.store.settings.text_scale())
    }

    /// Count newly scrolled blocks in Continuous Scroll mode (never double-counting).
    pub fn sync_continuous_scroll_chars(&mut self, mark_activity: bool) {
        if self.reader_layout != ReaderLayoutMode::ContinuousScroll
            || self.reader_peek_return.is_some()
        {
            return;
        }
        let Some(((bid, ch_idx, _), list_state)) = &self.reader_scroll_list else {
            return;
        };
        let Some(open) = &self.store.open_book else {
            return;
        };
        if open.id != *bid || open.current_chapter != *ch_idx {
            return;
        }
        let Some(chapter) = open.chapters.get(*ch_idx) else {
            return;
        };
        let top_ix = list_state.logical_scroll_top().item_ix;
        // Item zero is the title. Only blocks above the visible one are complete.
        let block_end = top_ix.saturating_sub(1).min(chapter.blocks.len());
        let hw = *self
            .reader_timer
            .scroll_high_water
            .get(ch_idx)
            .unwrap_or(&0);
        let can_count = self.reader_timer.can_count_chars(self.reader_tts_playing);
        if mark_activity {
            self.reader_timer.note_activity();
        }
        if block_end > hw {
            if can_count {
                crate::reader_history::Capture {
                    timer: &self.reader_timer,
                    foreground: self.history_foreground == Some(true),
                    peek: self.reader_peek_return.is_some(),
                    book: &open.id,
                    lang: open.lang,
                    index: *ch_idx,
                }
                .scroll(chapter, block_end);
                let mut gained = 0u64;
                for blk in &chapter.blocks[hw..block_end] {
                    match blk {
                        crate::store::ChapterBlock::Heading {
                            text, uncounted, ..
                        } if !*uncounted => {
                            gained += crate::reader_state::count_counted_chars(text, open.lang);
                        }
                        crate::store::ChapterBlock::Paragraph {
                            para_idx,
                            uncounted,
                            ..
                        } if !*uncounted => {
                            if let Some(p) = chapter.paragraphs.get(*para_idx) {
                                gained += crate::reader_state::count_counted_chars(p, open.lang);
                            }
                        }
                        _ => {}
                    }
                }
                self.reader_timer.add_chars(gained);
            }
            self.reader_timer
                .scroll_high_water
                .insert(*ch_idx, block_end);
        }
    }

    /// Persist any incremental delta of the live reading session into `reading_stats`
    /// without resetting `reader_timer` (crash-safe, day-boundary accurate, and reversible on Discard).
    pub fn sync_live_reading_session(&mut self) {
        if !self.reader_timer.has_session_data() && self.reader_timer.flushed_by_day.is_empty() {
            return;
        }
        let Some(open) = &self.store.open_book else {
            return;
        };
        let cur = self.reader_timer.current_day_totals();
        let prev = self.reader_timer.flushed_totals;
        let d_read_secs = cur.read_secs - prev.read_secs;
        let d_read_chars = cur.read_chars as i64 - prev.read_chars as i64;
        let d_listen_secs = cur.listen_secs - prev.listen_secs;
        let d_listen_chars = cur.listen_chars as i64 - prev.listen_chars as i64;
        let d_audio_secs = cur.audio_secs - prev.audio_secs;
        let d_audio_chars = cur.audio_chars as i64 - prev.audio_chars as i64;

        if d_read_secs.abs() < 0.5
            && d_read_chars == 0
            && d_listen_secs.abs() < 0.5
            && d_listen_chars == 0
            && d_audio_secs.abs() < 0.05
            && d_audio_chars == 0
        {
            self.reader_timer.last_flush_at = Instant::now();
            return;
        }

        let book_id = open.id.clone();
        let title = open.title.clone();
        let book_lang = open.lang;
        let total_chars: u64 = open.book_total_chars();
        let now = crate::store::now_unix();
        let base_id = self.reader_timer.session_id.clone();
        let first_day = self.reader_timer.flushed_by_day.keys().next().copied();
        let start_prog = self.reader_timer.start_book_progress;
        let end_prog = self.current_open_book_progress();
        let timer_started_unix = self.reader_timer.started_unix;

        let apply_i64 = |v: u64, d: i64| -> u64 {
            if d >= 0 {
                v.saturating_add(d as u64)
            } else {
                v.saturating_sub((-d) as u64)
            }
        };

        let day = rs::edit(|st| {
            let day = rs::day_of(now, &st.settings);
            let sess_id = match first_day {
                None => base_id.clone(),
                Some(fd) if fd == day => base_id.clone(),
                Some(_) => format!("{base_id}-d{day}"),
            };
            let b = st.books.entry(book_id.clone()).or_default();
            if b.title.is_empty() {
                b.title = title;
            }
            b.lang = book_lang;
            if total_chars > 0 && b.han_total != total_chars {
                b.han_total = total_chars;
            }
            let d = b.days.entry(day).or_default();
            d.read_secs = (d.read_secs + d_read_secs).max(0.0);
            d.read_chars = apply_i64(d.read_chars, d_read_chars);
            d.listen_secs = (d.listen_secs + d_listen_secs).max(0.0);
            d.listen_chars = apply_i64(d.listen_chars, d_listen_chars);
            d.audio_secs = (d.audio_secs + d_audio_secs).max(0.0);
            d.audio_chars = apply_i64(d.audio_chars, d_audio_chars);

            if let Some(existing) = b
                .sessions
                .iter_mut()
                .find(|s| s.id.as_deref() == Some(sess_id.as_str()))
            {
                existing.end = existing.end.max(now);
                existing.totals.read_secs = (existing.totals.read_secs + d_read_secs).max(0.0);
                existing.totals.read_chars = apply_i64(existing.totals.read_chars, d_read_chars);
                existing.totals.listen_secs =
                    (existing.totals.listen_secs + d_listen_secs).max(0.0);
                existing.totals.listen_chars =
                    apply_i64(existing.totals.listen_chars, d_listen_chars);
                existing.totals.audio_secs = (existing.totals.audio_secs + d_audio_secs).max(0.0);
                existing.totals.audio_chars = apply_i64(existing.totals.audio_chars, d_audio_chars);
                if existing.start_progress.is_none() {
                    existing.start_progress = start_prog;
                }
                if end_prog.is_some() {
                    existing.end_progress = end_prog;
                }
                if existing.totals.is_empty() {
                    b.sessions
                        .retain(|s| s.id.as_deref() != Some(sess_id.as_str()));
                }
            } else {
                let start_span = (d_read_secs.max(0.0) + d_listen_secs.max(0.0)).round() as u64;
                let start = if first_day.is_none() {
                    timer_started_unix
                        .filter(|&ts| ts > 0 && ts <= now)
                        .unwrap_or_else(|| now.saturating_sub(start_span))
                } else {
                    now.saturating_sub(start_span)
                };
                if b.first_read.is_none() {
                    b.first_read = Some(start);
                }
                let totals = rs::Day {
                    read_secs: d_read_secs.max(0.0),
                    read_chars: d_read_chars.max(0) as u64,
                    listen_secs: d_listen_secs.max(0.0),
                    listen_chars: d_listen_chars.max(0) as u64,
                    audio_secs: d_audio_secs.max(0.0),
                    audio_chars: d_audio_chars.max(0) as u64,
                };
                if !totals.is_empty() {
                    b.sessions.push(rs::Session {
                        id: Some(sess_id),
                        start,
                        end: now,
                        totals,
                        start_progress: if first_day.is_none() {
                            start_prog
                        } else {
                            end_prog
                        },
                        end_progress: end_prog,
                    });
                }
            }
            day
        });

        let entry = self.reader_timer.flushed_by_day.entry(day).or_default();
        entry.read_secs = (entry.read_secs + d_read_secs).max(0.0);
        entry.read_chars = apply_i64(entry.read_chars, d_read_chars);
        entry.listen_secs = (entry.listen_secs + d_listen_secs).max(0.0);
        entry.listen_chars = apply_i64(entry.listen_chars, d_listen_chars);
        entry.audio_secs = (entry.audio_secs + d_audio_secs).max(0.0);
        entry.audio_chars = apply_i64(entry.audio_chars, d_audio_chars);
        self.reader_timer.flushed_totals = cur;
        self.reader_timer.session_flushed_book_id = Some(book_id.clone());
        self.reader_timer.last_flush_at = Instant::now();

        rs::book_changed(&book_id);
        let _ = rs::save();
        self.store.refresh_reading_summary();
    }

    pub fn discard_reading_session(&mut self, cx: &mut Context<Self>) {
        hanstat::progress_history::send(
            serde_json::json!({"op":"erase","session":self.reader_timer.session_id}),
        );
        if let Some(book_id) = self.reader_timer.session_flushed_book_id.take() {
            let base_id = self.reader_timer.session_id.clone();
            let prefix = format!("{base_id}-d");
            let flushed_by_day = std::mem::take(&mut self.reader_timer.flushed_by_day);
            rs::edit(|st| {
                if let Some(b) = st.books.get_mut(&book_id) {
                    b.sessions.retain(|s| {
                        let Some(id) = s.id.as_deref() else {
                            return true;
                        };
                        id != base_id && !id.starts_with(&prefix)
                    });
                    for (day, amt) in flushed_by_day {
                        if let Some(d) = b.days.get_mut(&day) {
                            d.read_secs = (d.read_secs - amt.read_secs).max(0.0);
                            d.read_chars = d.read_chars.saturating_sub(amt.read_chars);
                            d.listen_secs = (d.listen_secs - amt.listen_secs).max(0.0);
                            d.listen_chars = d.listen_chars.saturating_sub(amt.listen_chars);
                            d.audio_secs = (d.audio_secs - amt.audio_secs).max(0.0);
                            d.audio_chars = d.audio_chars.saturating_sub(amt.audio_chars);
                            if d.is_empty() {
                                b.days.remove(&day);
                            }
                        }
                    }
                }
            });
            rs::book_changed(&book_id);
            let _ = rs::save();
            self.store.refresh_reading_summary();
        }
        self.reader_timer.discard();
        self.push_toast("Session discarded", cx);
    }

    pub fn current_open_book_progress(&self) -> Option<f32> {
        let open = self.store.open_book.as_ref()?;
        let from_place = rs::with(|st| st.places.get(&open.id).and_then(|p| p.progress));
        from_place.or_else(|| {
            self.store
                .books
                .iter()
                .find(|r| r.id == open.id)
                .map(|r| r.progress)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_session_summary_dialog(
        &self,
        session_ids: Vec<String>,
        book_id: String,
        book_title: String,
        lang: hanstat_reading_core::lang::Lang,
        is_past_session: bool,
        can_resume_reader: bool,
        start_unix: u64,
        end_unix: u64,
        segment_count: u32,
        totals: hanstat_stats::stats::SessionTotals,
        book_total_chars: u64,
        book_progress_start: Option<f32>,
        book_progress_end: f32,
    ) -> SessionSummaryDialogData {
        let (goal_listening, speed_audio, day_start_hour) = rs::with(|st| {
            (
                st.settings.goal_listening,
                st.settings.speed_audio,
                st.settings.day_start_hour,
            )
        });
        let today = rs::local_day(crate::store::now_unix() as f64, day_start_hour);
        let avg_speed_cpm = rs::measured_now_of(lang);
        let effective_cpm = self.store.settings.effective_cpm_of(lang, avg_speed_cpm);
        let session_cpm = hanstat_stats::stats::session_speed_cpm(&totals, speed_audio);
        let speed_for_est = session_cpm.unwrap_or(effective_cpm).max(30.0);
        let clamped_end = book_progress_end.clamp(0.0, 1.0);
        let est_remaining_secs = if book_total_chars > 0 && clamped_end < 0.995 {
            let rem_chars = book_total_chars as f64 * (1.0 - f64::from(clamped_end));
            Some((rem_chars / speed_for_est) * 60.0)
        } else {
            None
        };

        let (
            day_total_secs,
            day_total_chars,
            day_goal,
            day_goal_met,
            streak_current,
            streak_longest,
        ) = if is_past_session {
            let ref_ts = end_unix.max(start_unix);
            let session_day = if ref_ts > 0 {
                rs::local_day(ref_ts as f64, day_start_hour)
            } else {
                today
            };
            let (d_totals, goal, met) = rs::day_snapshot(session_day, lang);
            let eff = rs::goal_day(&d_totals, goal_listening);
            (eff.read_secs, eff.read_chars, goal, met, 0, 0)
        } else {
            let summary = rs::with(|st| st.summary_for(today, Some(lang)));
            let today_day = summary.days.get(&today).copied().unwrap_or_default();
            let eff = summary.goal_day(&today_day);
            let met = summary.goal.is_some_and(|g| g.met(&eff));
            (
                eff.read_secs,
                eff.read_chars,
                summary.goal,
                met,
                summary.read_streak.0,
                summary.read_streak.1,
            )
        };

        SessionSummaryDialogData {
            session_ids,
            book_id,
            book_title,
            lang,
            is_past_session,
            can_resume_reader,
            start_unix,
            end_unix: end_unix.max(start_unix),
            segment_count: segment_count.max(1),
            totals,
            goal_listening,
            speed_audio,
            avg_speed_cpm,
            book_total_chars,
            book_progress_start,
            book_progress_end: clamped_end,
            est_remaining_secs,
            day_total_secs,
            day_total_chars,
            day_goal,
            day_goal_met,
            streak_current,
            streak_longest,
        }
    }

    /// Finalize the active reading session, flush to disk, reset the timer, and optionally
    /// open the Reading Session Summary modal if the session exceeded 5 minutes and the setting is on.
    /// Returns `true` if a summary popup was opened.
    pub fn finish_reading_session(
        &mut self,
        keep_paused: bool,
        allow_popup: bool,
        can_resume_reader: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        // Always persist the exact reading place first (even if the user read
        // for < 5 seconds or had the reading timer paused!).
        self.save_reading_position();
        for sentence in self.tts.drain_completed_sentences() {
            self.record_audio(sentence);
        }
        if self.reader_layout == ReaderLayoutMode::ContinuousScroll {
            self.sync_continuous_scroll_chars(false);
        }

        let now = crate::store::now_unix();
        let cur = self.reader_timer.current_day_totals();
        let totals = hanstat_stats::stats::SessionTotals {
            read_secs: cur.read_secs,
            read_chars: cur.read_chars,
            listen_secs: cur.listen_secs,
            listen_chars: cur.listen_chars,
            audio_secs: cur.audio_secs,
            audio_chars: cur.audio_chars,
        };
        let span_secs = (cur.read_secs.max(0.0) + cur.listen_secs.max(0.0)).round() as u64;
        let start_unix = self
            .reader_timer
            .started_unix
            .filter(|&ts| ts > 0 && ts <= now)
            .unwrap_or_else(|| now.saturating_sub(span_secs));
        let start_prog = self.reader_timer.start_book_progress;
        let end_prog = self.current_open_book_progress().unwrap_or(0.0);
        let open_meta = self.store.open_book.as_ref().map(|b| {
            let analysis_total = self
                .full_analysis
                .as_ref()
                .filter(|a| a.id == b.id)
                .map(|a| {
                    if b.lang.spec().count_unit == hanstat_reading_core::lang::CountUnit::Words {
                        a.report.words_total
                    } else {
                        a.report.han_total
                    }
                })
                .unwrap_or(0);
            let total_chars = b.book_total_chars().max(analysis_total);
            (b.id.clone(), b.title.clone(), b.lang, total_chars)
        });

        let worthy = self.reader_timer.active_secs >= 5.0
            || self.reader_timer.chars_read > 0
            || self.reader_timer.listen_secs >= 5.0
            || self.reader_timer.listen_chars > 0
            || self.reader_timer.audio_chars > 0
            || !self.reader_timer.flushed_by_day.is_empty();
        if worthy {
            self.sync_live_reading_session();
        } else if self.store.open_book.is_some() {
            self.store.refresh_reading_summary();
        }

        if worthy && let Some(meta) = &open_meta {
            crate::views::progress::vocabulary::check_achievements(self, meta.2, cx)
        }
        if keep_paused {
            self.reader_timer.reset_paused();
        } else {
            self.reader_timer.reset();
        }

        if allow_popup && let Some((book_id, book_title, lang, book_total_chars)) = open_meta {
            let (popup_on, goal_listening) = rs::with(|st| {
                (
                    st.settings.session_summary_popup,
                    st.settings.goal_listening,
                )
            });
            if popup_on
                && hanstat_stats::stats::should_show_session_summary(&totals, goal_listening)
            {
                let data = self.build_session_summary_dialog(
                    Vec::new(),
                    book_id,
                    book_title,
                    lang,
                    false,
                    can_resume_reader,
                    start_unix,
                    now,
                    1,
                    totals,
                    book_total_chars,
                    start_prog,
                    end_prog,
                );
                self.session_summary_dialog = Some(data);
                self.push_modal(ActiveModal::SessionSummary);
                cx.notify();
                return true;
            }
        }
        false
    }

    pub(super) fn record_audio(
        &mut self,
        (chars, seconds, para, start, text): crate::tts_engine::CompletedSentence,
    ) {
        if let Some(open) = &self.store.open_book {
            crate::reader_history::Capture {
                timer: &self.reader_timer,
                foreground: self.history_foreground == Some(true),
                peek: self.reader_peek_return.is_some(),
                book: &open.id,
                lang: open.lang,
                index: open.current_chapter,
            }
            .completed(para, start, &text, seconds);
        }
        self.reader_timer.record_tts_sentence(chars, seconds);
    }

    pub fn flush_reading_session(&mut self) {
        // Always persist the exact reading place first (even if the user read
        // for < 5 seconds or had the reading timer paused!).
        self.save_reading_position();
        for sentence in self.tts.drain_completed_sentences() {
            self.record_audio(sentence);
        }
        if self.reader_layout == ReaderLayoutMode::ContinuousScroll {
            self.sync_continuous_scroll_chars(false);
        }

        let worthy = self.reader_timer.active_secs >= 5.0
            || self.reader_timer.chars_read > 0
            || self.reader_timer.listen_secs >= 5.0
            || self.reader_timer.listen_chars > 0
            || self.reader_timer.audio_chars > 0
            || !self.reader_timer.flushed_by_day.is_empty();
        if worthy {
            self.sync_live_reading_session();
        } else if self.store.open_book.is_some() {
            self.store.refresh_reading_summary();
        }
        self.reader_timer.reset();
    }

    /// Start or stop reading session tracking in the reader (toolbar toggle, Stats popover, or `P`).
    /// Stopping ends & resets the session and shows the summary popup if > 5 min.
    pub fn toggle_reader_tracking(&mut self, cx: &mut Context<Self>) {
        if self.reader_timer.idle_paused && !self.reader_timer.paused {
            self.reader_timer.note_activity();
            self.push_toast("Reading timer running", cx);
            cx.notify();
            return;
        }
        if !self.reader_timer.paused {
            self.reader_stats_open = false;
            let had_data = self.reader_timer.has_session_data()
                || !self.reader_timer.flushed_by_day.is_empty();
            let opened = self.finish_reading_session(true, true, true, cx);
            if had_data
                && self.dropbox_config.auto_sync
                && is_dropbox_connected()
                && !self.dropbox_syncing
            {
                self.dropbox_startup_done = true;
                self.dropbox_last_auto_sync = Instant::now();
                self.sync_dropbox_internal(false, cx);
            }
            if !opened {
                self.push_toast("Reading timer stopped (P to start)", cx);
            }
        } else {
            self.reader_timer.paused = false;
            let prog = self.current_open_book_progress();
            self.reader_timer
                .ensure_started(crate::store::now_unix(), prog);
            self.reader_timer.note_activity();
            self.push_toast("Reading timer running", cx);
        }
        cx.notify();
    }

    pub fn resume_reader_tracking_from_summary(&mut self, cx: &mut Context<Self>) {
        self.close_active_modal(None, cx);
        if self.route == Route::Reader && self.reader_timer.paused {
            self.reader_timer.paused = false;
            let prog = self.current_open_book_progress();
            self.reader_timer
                .ensure_started(crate::store::now_unix(), prog);
            self.reader_timer.note_activity();
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_past_session_summary(
        &mut self,
        book_id: String,
        book_title: String,
        book_lang: hanstat_reading_core::lang::Lang,
        book_total_chars: u64,
        merged: hanstat_stats::stats::MergedBookSession,
        cx: &mut Context<Self>,
    ) {
        let cur_prog = rs::with(|st| {
            let place = st.places.get(&book_id);
            let place_p = place.and_then(|p| p.progress);
            let finished = st.books.get(&book_id).is_some_and(|b| b.finished.is_some())
                || place.is_some_and(|p| p.is_finished());
            let read_and_listen = st
                .books
                .get(&book_id)
                .map(|b| {
                    let t = b.totals();
                    t.read_chars.saturating_add(t.listen_chars)
                })
                .unwrap_or(0);
            crate::store::compute_book_progress(
                finished,
                place_p,
                read_and_listen,
                book_total_chars,
            )
        });
        let end_prog = merged.end_progress.unwrap_or(cur_prog);
        let data = self.build_session_summary_dialog(
            merged.session_ids,
            book_id,
            book_title,
            book_lang,
            true,
            false,
            merged.start_secs,
            merged.end_secs,
            merged.segment_count,
            merged.totals,
            book_total_chars,
            merged.start_progress,
            end_prog,
        );
        self.session_summary_dialog = Some(data);
        self.push_modal(ActiveModal::SessionSummary);
        cx.notify();
    }

    pub fn request_remove_sessions(
        &mut self,
        info: RemoveSessionConfirm,
        cx: &mut Context<Self>,
    ) {
        if info.session_ids.is_empty() {
            return;
        }
        let from_summary = info.from_summary;
        self.remove_session_confirm = Some(info);
        self.push_modal(ActiveModal::RemoveSessionConfirm);
        if from_summary {
            self.modal_return = Some(ActiveModal::SessionSummary);
        }
        cx.notify();
    }

    pub fn confirm_remove_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(info) = self.remove_session_confirm.take() else {
            return;
        };
        self.active_modal = None;
        self.modal_return = None;
        if self.session_summary_dialog.as_ref().is_some_and(|d| {
            d.session_ids
                .iter()
                .any(|id| info.session_ids.iter().any(|r| r == id))
        }) {
            self.session_summary_dialog = None;
        }
        let removed = rs::remove_sessions(&info.session_ids);
        // Ensure both reading-stats.sqlite and progress.sqlite have processed the removal
        // before Progress reloads.
        rs::flush();
        self.store.refresh_reading_summary();
        crate::views::progress::vocabulary::on_sessions_removed(self, &info.session_ids, cx);
        if removed > 0 {
            self.trigger_dropbox_sync_soon(cx);
        }
        let toast = if removed <= 1 {
            "Reading session removed".to_owned()
        } else {
            format!("{removed} reading sessions removed")
        };
        self.push_toast(toast, cx);
        cx.notify();
    }
}
