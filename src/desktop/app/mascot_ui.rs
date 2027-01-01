//! The mascot and the goal sound.

use super::*;

impl YeduApp {
    pub fn import_custom_goal_sound(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose custom daily-goal sound (.opus, .ogg, .wav, .mp3)".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let res = cx
                .background_executor()
                .spawn(async move { crate::mascot::import_custom_goal_sound_file(&path) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => {
                    crate::sync_files::note_added("goal_sound", &[crate::sync_files::GOAL_SOUND]);
                    rs::update_meta(|st| {
                        st.settings.goal_sound = true;
                        st.settings.goal_sound_voice = Some("file".to_owned());
                        st.settings.goal_sound_made = "file".to_owned();
                    });
                    let _ = rs::save();
                    crate::sync_backend::touch_sync_settings(&["mascot_sound", "tracker"]);
                    app.push_toast("Imported custom daily-goal sound", cx);
                    cx.notify();
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn synthesize_custom_goal_sound(&mut self, cx: &mut Context<Self>) {
        if self.goal_sound_synth_busy {
            return;
        }
        let text = self.goal_sound_text_input.read(cx).value.trim().to_owned();
        if text.is_empty() {
            self.push_toast("Enter custom cheer text first", cx);
            return;
        }
        self.goal_sound_synth_busy = true;
        let tts_cfg = self.tts.config.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let text_bg = text.clone();
            let res =
                cx.background_executor()
                    .spawn(async move {
                        crate::mascot::synthesize_goal_sound_blocking(&text_bg, &tts_cfg)
                    })
                    .await;
            let _ = this.update(cx, |app, cx| {
                app.goal_sound_synth_busy = false;
                match res {
                    Ok(voice_id) => {
                        crate::sync_files::note_added(
                            "goal_sound",
                            &[crate::sync_files::GOAL_SOUND],
                        );
                        let made = format!("{voice_id}\n{text}");
                        rs::update_meta(|st| {
                            st.settings.goal_sound = true;
                            st.settings.goal_sound_voice = Some(voice_id.clone());
                            st.settings.goal_sound_text = text.clone();
                            st.settings.goal_sound_made = made;
                        });
                        let _ = rs::save();
                        crate::sync_backend::touch_sync_settings(&["mascot_sound", "tracker"]);
                        app.push_toast("Synthesised custom daily-goal cheer", cx);
                    }
                    Err(e) => app.push_toast(format!("Synthesis failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn preview_goal_sound(&mut self, cx: &mut Context<Self>) {
        let (voice, text, made) = rs::with(|st| {
            (
                st.settings.goal_sound_voice.clone(),
                st.settings.goal_sound_text.clone(),
                st.settings.goal_sound_made.clone(),
            )
        });
        let design = self.store.settings.mascot_design;
        let (_cheer, _secs, _handle) =
            crate::mascot::play_goal_met_voice(design, voice.as_deref(), &text, &made, true);
        self.push_toast("Playing daily-goal sound preview…", cx);
    }

    pub fn reset_custom_goal_sound(&mut self, everywhere: bool, cx: &mut Context<Self>) {
        crate::mascot::clear_custom_goal_sound();
        crate::sync_files::note_deleted("goal_sound", &[crate::sync_files::GOAL_SOUND], everywhere);
        rs::update_meta(|st| {
            st.settings.goal_sound_voice = None;
            st.settings.goal_sound_text.clear();
            st.settings.goal_sound_made.clear();
        });
        let _ = rs::save();
        crate::sync_backend::touch_sync_settings(&["mascot_sound", "tracker"]);
        cx.notify();
    }

    pub fn add_custom_mascot_line_bg(&mut self, cx: &mut Context<Self>) {
        if self.mascot_line_busy {
            return;
        }
        let text = self.mascot_line_input.read(cx).value.trim().to_owned();
        if text.is_empty() {
            self.push_toast("Enter a quote line first", cx);
            return;
        }
        let synth = self.mascot_line_synth;
        let tts_cfg = self.tts.config.clone();
        self.mascot_line_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { add_custom_line_blocking(text, synth, &tts_cfg) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.mascot_line_busy = false;
                match res {
                    Ok((line, warn)) => {
                        app.mascot_line_input.update(cx, |i, cx| {
                            i.set_value("");
                            cx.notify();
                        });
                        app.mascot_custom_lines = load_custom_lines();
                        if let Some(w) = warn {
                            app.push_toast(
                                format!("Added mascot line (text only — synthesis failed: {w})"),
                                cx,
                            );
                        } else {
                            app.push_toast(format!("Added mascot line ({})", line.voice_label), cx);
                        }
                    }
                    Err(e) => app.push_toast(e, cx),
                }
            });
        })
        .detach();
    }

    pub fn delete_custom_mascot_line(&mut self, id: &str, cx: &mut Context<Self>) {
        let _ = delete_custom_line(id);
        self.mascot_custom_lines = load_custom_lines();
        self.push_toast("Removed custom mascot line", cx);
    }

    /// Temporarily pause Read aloud while the mascot speaks a goal cheer or
    /// spoken break reminder, resuming automatically once it finishes.
    pub fn pause_read_aloud_for_mascot(&mut self, secs: f64) {
        if self.tts.is_playing() {
            self.tts.set_goal_sound_pause(true);
            let dur_s = if secs > 0.2 {
                (secs + 0.35).clamp(1.2, 12.0)
            } else {
                2.0
            };
            self.goal_sound_resume_at = Some(Instant::now() + Duration::from_secs_f64(dur_s));
        }
    }

    pub fn resume_read_aloud_from_mascot(&mut self) {
        if self.goal_sound_resume_at.take().is_some() {
            self.tts.set_goal_sound_pause(false);
        }
    }

    pub fn dismiss_mascot_reminder(&mut self, cx: &mut Context<Self>) -> bool {
        let dismissed = self.mascot_view.update(cx, |mv, cx| {
            let was = mv.state.dismiss_reminder();
            if was {
                cx.notify();
            }
            was
        });
        if dismissed {
            self.resume_read_aloud_from_mascot();
        }
        dismissed
    }

    pub fn check_goal_celebration(&mut self, cx: &mut Context<Self>) -> bool {
        let now_met = if let Some(goal) = self.store.summary.goal {
            let today = self
                .store
                .summary
                .days
                .get(&self.store.summary.today)
                .copied()
                .unwrap_or_default();
            let goal_listening = self.store.summary.goal_listening;
            let base_secs = if goal_listening {
                today.read_secs + today.listen_secs
            } else {
                today.read_secs
            };
            let base_chars = if goal_listening {
                today.read_chars + today.listen_chars
            } else {
                today.read_chars
            };
            let live_secs = self.reader_timer.unflushed_read_secs()
                + if goal_listening {
                    (self.reader_timer.listen_secs - self.reader_timer.flushed_totals.listen_secs)
                        .max(0.0)
                } else {
                    0.0
                };
            let live_chars = self.reader_timer.unflushed_read_chars()
                + if goal_listening {
                    self.reader_timer
                        .listen_chars
                        .saturating_sub(self.reader_timer.flushed_totals.listen_chars)
                } else {
                    0
                };
            let mins_ok =
                goal.minutes == 0 || (base_secs + live_secs) >= f64::from(goal.minutes) * 60.0;
            let chars_ok = goal.chars == 0 || (base_chars + live_chars) >= goal.chars;
            (goal.minutes > 0 || goal.chars > 0) && mins_ok && chars_ok
        } else {
            false
        };

        if now_met && !self.goal_was_met {
            self.goal_was_met = true;
            let (glow, sound, gs_voice, gs_text, gs_made) = rs::with(|st| {
                (
                    st.settings.goal_glow,
                    st.settings.goal_sound,
                    st.settings.goal_sound_voice.clone(),
                    st.settings.goal_sound_text.clone(),
                    st.settings.goal_sound_made.clone(),
                )
            });
            if glow {
                self.goal_celebrate_until = Some(Instant::now() + Duration::from_secs(5));
            }
            let (cheer_text, cheer_secs, cheer_voice) = play_goal_met_voice(
                self.store.settings.mascot_design,
                gs_voice.as_deref(),
                &gs_text,
                &gs_made,
                sound,
            );
            if sound {
                self.pause_read_aloud_for_mascot(cheer_secs);
            }
            let settings = self.store.settings.clone();
            self.mascot_view.update(cx, |mv, cx| {
                mv.state
                    .trigger_cheer(cheer_text, cheer_secs, cheer_voice, &settings);
                cx.notify();
            });
            return true;
        } else if !now_met {
            self.goal_was_met = false;
        }
        false
    }

    /// One line about new achievements, spoken by the mascot when it is on.
    /// Nothing sounds while the daily goal is celebrated or a book is read aloud.
    pub fn tell_achievement(&mut self, say: String, cx: &mut Context<Self>) {
        let settings = self.store.settings.clone();
        let busy = self
            .goal_celebrate_until
            .is_some_and(|u| Instant::now() < u)
            || self.tts.is_playing()
            || self.active_modal.is_some()
            || self.is_reading();
        if !settings.mascot || busy {
            self.push_toast(say, cx);
        } else {
            let sound = rs::with(|st| st.settings.goal_sound);
            let (text, secs, voice) = achievement_cheer(
                settings.mascot_design,
                &self.mascot_custom_lines,
                &say,
                sound,
            );
            self.mascot_view.update(cx, |mv, cx| {
                mv.state.trigger_cheer(text, secs, voice, &settings);
                cx.notify();
            });
        }
        cx.notify();
    }

    pub fn begin_mascot_drag(&mut self, ev: &MouseDownEvent) {
        let start_pos = self.store.settings.mascot_pos.unwrap_or([1.0, 1.0]);
        self.mascot_drag = Some(MascotDragState {
            start_mouse: (ev.position.x.into(), ev.position.y.into()),
            start_pos,
            moved: false,
        });
    }

    pub fn update_mascot_drag(
        &mut self,
        ev: &MouseMoveEvent,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.mascot_drag.is_some() && ev.pressed_button != Some(MouseButton::Left) {
            self.finish_mascot_drag(cx);
            return;
        }
        if let Some(drag) = &mut self.mascot_drag {
            let mx: f32 = ev.position.x.into();
            let my: f32 = ev.position.y.into();
            let dx = mx - drag.start_mouse.0;
            let dy = my - drag.start_mouse.1;
            if dx.hypot(dy) > 6.0 {
                drag.moved = true;
            }
            if drag.moved {
                let vp = win.viewport_size();
                let vp_w: f32 = vp.width.into();
                let vp_h: f32 = vp.height.into();
                let (sprite_w, sprite_h) =
                    crate::mascot::sprite_logical_size(&self.store.settings, win.scale_factor());
                let room_x = (vp_w - sprite_w - 36.0).max(1.0);
                let room_y = (vp_h - sprite_h - 88.0).max(1.0);
                let nx = (drag.start_pos[0] + dx / room_x).clamp(0.0, 1.0);
                let ny = (drag.start_pos[1] + dy / room_y).clamp(0.0, 1.0);
                self.store.settings.mascot_pos = Some([nx, ny]);
                self.mascot_view.update(cx, |mv, cx| {
                    mv.state.set_dragging(true);
                    cx.notify();
                });
            }
        }
    }

    pub fn finish_mascot_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.mascot_drag.take() {
            if drag.moved {
                self.mascot_view.update(cx, |mv, _| {
                    mv.state.set_dragging(false);
                });
                let _ = self.store.settings.save();
                touch_sync_settings(&["app_appearance"]);
            } else {
                let dismissed = self.mascot_view.update(cx, |mv, cx| {
                    mv.state.set_dragging(false);
                    if mv.state.dismiss_reminder() {
                        cx.notify();
                        true
                    } else {
                        false
                    }
                });
                if dismissed {
                    self.resume_read_aloud_from_mascot();
                } else {
                    let settings = self.store.settings.clone();
                    let custom_lines = self.mascot_custom_lines.clone();
                    self.mascot_view.update(cx, |mv, cx| {
                        mv.state.on_click_for(&settings, &custom_lines);
                        cx.notify();
                    });
                }
            }
        }
    }
}
