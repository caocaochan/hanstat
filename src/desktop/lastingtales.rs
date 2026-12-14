//! Native Catppuccin GPUI UI and controller for LastingTales.
//!
//! Compiled only when the off-by-default Cargo feature `lastingtales` is
//! enabled. Default/release builds compile a zero-cost stub and include a test
//! asserting LastingTales is absent from `SettingsPage`.

#[cfg(feature = "lastingtales")]
mod imp {
    use crate::app::{ActiveModal, SettingsPage, YeduApp};
    use crate::components::{
        ButtonVariant, button, card, kicker, pill_badge, progress_bar, segmented_item,
        segmented_track, tip, toggle_switch,
    };
    use crate::icons::{Icon, icon};
    use crate::quote_export::rgba_to_render_image;
    use crate::store::fmt_int;
    use crate::text_input::TextInput;
    use crate::theme::{YeduTheme, mix, with_alpha};
    use gpui::{
        AnyElement, Context, CursorStyle, Div, Entity, FontWeight, Hsla, ObjectFit, RenderImage,
        Rgba, SharedString, Window, div, img, linear_color_stop, linear_gradient, prelude::*, px,
    };
    use hanstat::lastingtales::INTEGRATION_URL;
    use hanstat::lastingtales::api::{
        ApiError, ApiErrorCode, FinishJourneyRequest, Journey, MAX_AUTHOR_CHARS, MAX_COMMENT_CHARS,
        MAX_COUNT_VALUE, MAX_PROGRESS, MAX_REVIEW_CHARS, MAX_TITLE_CHARS, MediaType,
        PatchJourneyRequest, SUGGESTION_LANGUAGES, SUGGESTION_REGIONS, SearchResponse,
        SuggestionRequest, SuggestionResponse,
    };
    use hanstat::lastingtales::auth::SIGN_IN_TIMEOUT;
    use hanstat::lastingtales::cover::{MAX_COVER_BYTES, PreparedCover};
    use hanstat::lastingtales::store::{BookLink, BookMetadata, Store, default_chapter_offset};
    use hanstat::lastingtales::worker::{Event, Task, Worker, is_session_ended};
    use hanstat::settings::LastingTalesPostMode;
    use std::collections::{HashMap, HashSet};
    use std::path::Path;
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Instant;

    static LASTINGTALES_ICON_PNG: &[u8] = include_bytes!("../../assets/lastingtales.png");

    /// Render the bespoke LastingTales speech-bubble bookmark icon tinted to
    /// `tint` (so it stays crisp on both Catppuccin Mocha and Latte, and on all
    /// 17 Reader themes).
    pub fn lt_icon(size_px: f32, tint: Hsla) -> Div {
        let render_img = tinted_lt_icon(tint);
        div()
            .flex_none()
            .w(px(size_px))
            .h(px(size_px))
            .flex()
            .items_center()
            .justify_center()
            .child(
                img(render_img)
                    .w(px(size_px))
                    .h(px(size_px))
                    .object_fit(ObjectFit::Contain),
            )
    }

    fn tinted_lt_icon(tint: Hsla) -> Arc<RenderImage> {
        static ALPHA_MASK: OnceLock<(u32, u32, Vec<u8>)> = OnceLock::new();
        static CACHE: OnceLock<Mutex<HashMap<u32, Arc<RenderImage>>>> = OnceLock::new();

        let rgba: Rgba = tint.into();
        let r = (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8;
        let g = (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8;
        let b = (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8;
        let a_scale = rgba.a.clamp(0.0, 1.0);
        let a_key = (a_scale * 255.0).round() as u8;
        let key = u32::from_be_bytes([r, g, b, a_key]);

        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return hit.clone();
        }

        let (w, h, alphas) = ALPHA_MASK.get_or_init(|| {
            let decoded = image::load_from_memory(LASTINGTALES_ICON_PNG)
                .expect("bundled assets/lastingtales.png must decode")
                .to_rgba8();
            let (w, h) = decoded.dimensions();
            let alphas: Vec<u8> = decoded.pixels().map(|p| p.0[3]).collect();
            (w, h, alphas)
        });

        let mut buf = image::RgbaImage::new(*w, *h);
        for (px_out, &mask_a) in buf.pixels_mut().zip(alphas.iter()) {
            let out_a = ((mask_a as f32) * a_scale).round().clamp(0.0, 255.0) as u8;
            px_out.0 = [r, g, b, out_a];
        }
        let handle = rgba_to_render_image(buf);
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() > 32 {
            guard.clear();
        }
        guard.insert(key, handle.clone());
        handle
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ModalTab {
        Overview,
        Finish,
        Link,
        EditCounts,
        Suggest,
    }

    pub struct LtInputs {
        pub search_title: Entity<TextInput>,
        pub search_author: Entity<TextInput>,
        pub progress_num: Entity<TextInput>,
        pub progress_comment: Entity<TextInput>,
        pub finish_progress: Entity<TextInput>,
        pub finish_comment: Entity<TextInput>,
        pub finish_review: Entity<TextInput>,
        pub edit_chars: Entity<TextInput>,
        pub edit_main: Entity<TextInput>,
        pub edit_extra: Entity<TextInput>,
        pub suggest_name: Entity<TextInput>,
        pub suggest_author: Entity<TextInput>,
        pub suggest_chars: Entity<TextInput>,
        pub suggest_main: Entity<TextInput>,
        pub suggest_extra: Entity<TextInput>,
    }

    impl LtInputs {
        pub fn new(cx: &mut Context<YeduApp>) -> Self {
            let mk = |key: &'static str,
                      ph: &'static str,
                      leading: Option<Icon>,
                      cx: &mut Context<YeduApp>| {
                let parent = cx.entity().downgrade();
                cx.new(|cx| {
                    TextInput::new(ph, leading, cx).on_change(move |_, _, cx| {
                        let _ = parent.update(cx, |app, cx| {
                            if let Some(m) = &mut app.lt.modal {
                                m.edited_inputs.insert(key);
                            }
                            cx.notify();
                        });
                    })
                })
            };
            Self {
                search_title: mk(
                    "search_title",
                    "Title or pinyin (e.g. tianguan)…",
                    Some(Icon::MagnifyingGlass),
                    cx,
                ),
                search_author: mk("search_author", "Author (optional)…", Some(Icon::User), cx),
                progress_num: mk("progress_num", "Chapter number (0–100000)", None, cx),
                progress_comment: mk(
                    "progress_comment",
                    "Optional note for your reading log…",
                    Some(Icon::Pencil),
                    cx,
                ),
                finish_progress: mk(
                    "finish_progress",
                    "Leave blank for server default",
                    None,
                    cx,
                ),
                finish_comment: mk(
                    "finish_comment",
                    "Optional note on your Finished event…",
                    Some(Icon::Pencil),
                    cx,
                ),
                finish_review: mk(
                    "finish_review",
                    "Optional review saved on this journey…",
                    None,
                    cx,
                ),
                edit_chars: mk("edit_chars", "Catalog default", None, cx),
                edit_main: mk("edit_main", "Catalog default", None, cx),
                edit_extra: mk("edit_extra", "Catalog default", None, cx),
                suggest_name: mk(
                    "suggest_name",
                    "Book or web novel title (required)",
                    None,
                    cx,
                ),
                suggest_author: mk("suggest_author", "Author name (optional)", None, cx),
                suggest_chars: mk("suggest_chars", "Optional", None, cx),
                suggest_main: mk("suggest_main", "Optional", None, cx),
                suggest_extra: mk("suggest_extra", "Optional", None, cx),
            }
        }
    }

    fn set_input(input: &Entity<TextInput>, value: impl Into<String>, cx: &mut Context<YeduApp>) {
        let value = value.into();
        input.update(cx, |i, cx| {
            i.set_value(value);
            cx.notify();
        });
    }

    fn render_lt_input(
        input: &Entity<TextInput>,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<YeduApp>,
    ) -> AnyElement {
        input.update(cx, |inp, cx| {
            inp.render_with_theme(th, window, cx).into_any_element()
        })
    }

    pub struct BookModalState {
        pub book_id: String,
        pub book_title: String,
        /// Populated when opening the modal directly from an unlinked open
        /// journey in `Settings → LastingTales` (so `book_id` is empty).
        pub standalone_journey: Option<Journey>,
        pub current_spine: Option<u32>,
        pub default_offset: i32,
        pub tab: ModalTab,
        pub preparing: bool,
        pub metadata: BookMetadata,
        /// Input fields edited or cleared by the user since this modal opened,
        /// so background metadata/journey refreshes never overwrite user edits.
        pub edited_inputs: HashSet<&'static str>,

        // Search
        pub search_page: u32,
        pub search_busy: bool,
        pub search_result: Option<SearchResponse>,
        pub search_error: Option<String>,
        pub thumbs: HashMap<String, Option<Arc<RenderImage>>>,
        pub thumbs_asked: HashSet<String>,

        // Progress posting
        pub posting_progress: bool,
        pub progress_feedback: Option<Result<String, String>>,
        pub progress_cap_total: Option<u32>,

        // Finish journey
        /// Exact prefilled chapter string; if left unchanged (or blank), we
        /// omit `progress` from JSON so the server's never-backwards default applies.
        pub finish_initial_progress: String,
        /// Rating in half-star steps (`1..=10` -> `0.5..=5.0`).
        pub finish_rating_half: Option<u8>,
        pub finish_busy: bool,
        pub finish_error: Option<String>,
        pub finish_cap_total: Option<u32>,
        pub finish_done: Option<String>,

        // Edit counts
        pub edit_busy: bool,
        pub edit_error: Option<String>,
        pub edit_conflict_progress: Option<u32>,
        pub edit_return_tab: ModalTab,

        // Suggest title
        pub suggest_type: MediaType,
        pub suggest_language: String,
        pub suggest_region: String,
        pub suggest_include_cover: bool,
        pub prepared_cover: Option<PreparedCover>,
        pub cover_preview: Option<Arc<RenderImage>>,
        pub cover_error: Option<String>,
        pub suggest_busy: bool,
        pub suggest_error: Option<String>,
        pub suggest_done: Option<SuggestionResponse>,

        // Start journey
        pub starting_media_id: Option<String>,
        pub start_error: Option<String>,
        pub confirm_unlink: bool,
    }

    pub struct LtState {
        loaded: bool,
        worker: Option<Worker>,
        pub store: Store,
        pub session_probed: bool,
        pub connected: bool,
        pub signing_in: bool,
        pub sign_in_started: Option<Instant>,
        startup_journeys_fetched: bool,
        pub busy_journeys: bool,
        pub status: Option<String>,
        pub error: Option<String>,
        pub confirm_disconnect: bool,
        pub inputs: LtInputs,
        pub modal: Option<BookModalState>,
    }

    impl LtState {
        pub fn new(cx: &mut Context<YeduApp>) -> Self {
            Self {
                loaded: false,
                worker: None,
                store: Store::default(),
                session_probed: false,
                connected: false,
                signing_in: false,
                sign_in_started: None,
                startup_journeys_fetched: false,
                busy_journeys: false,
                status: None,
                error: None,
                confirm_disconnect: false,
                inputs: LtInputs::new(cx),
                modal: None,
            }
        }
    }

    impl YeduApp {
        pub fn lt_ensure_ready(&mut self) {
            if !self.lt.loaded {
                self.lt.loaded = true;
                self.lt.store = Store::load();
                if self.lt.store.clear_expired_rate_limit() {
                    let _ = self.lt.store.save();
                }
            }
            if self.lt.worker.is_none() {
                let worker = Worker::spawn(hanstat::noop_repaint());
                worker.send(Task::ProbeSession);
                self.lt.worker = Some(worker);
            }
        }

        pub fn lt_book_summary(&self, book_id: &str) -> Option<String> {
            let link = self.lt.store.link(book_id)?;
            if link.journey_id.is_some() {
                match (link.last_posted_progress, link.cached_total) {
                    (Some(p), Some(t)) => Some(format!("Ch. {p}/{t}")),
                    (Some(p), None) => Some(format!("Ch. {p}")),
                    (None, Some(t)) => Some(format!("0/{t}")),
                    (None, None) => Some("Linked".to_owned()),
                }
            } else if link.pending_suggestion_id.is_some() {
                Some("Pending".to_owned())
            } else if !link.media_id.is_empty() {
                Some("Closed".to_owned())
            } else {
                None
            }
        }

        pub fn lt_book_has_active_journey(&self, book_id: &str) -> bool {
            self.lt
                .store
                .link(book_id)
                .is_some_and(|l| l.journey_id.is_some())
        }

        #[allow(dead_code)]
        pub fn lt_rekey(&mut self, old: &str, new: &str) {
            self.lt_ensure_ready();
            if self.lt.store.rekey(old, new) {
                let _ = self.lt.store.save();
            }
            if let Some(m) = &mut self.lt.modal
                && m.book_id == old
            {
                m.book_id = new.to_owned();
            }
        }

        pub fn lt_open_book(
            &mut self,
            book_id: &str,
            path: &Path,
            current_spine: Option<u32>,
            cx: &mut Context<Self>,
        ) {
            self.lt_ensure_ready();
            let entry = self.store.history.find(book_id).cloned();
            let default_offset =
                default_chapter_offset(entry.as_ref().and_then(|e| e.sections.as_deref()));
            let spine = current_spine.or_else(|| {
                hanstat::reading_stats::with(|s| s.places.get(book_id).map(|p| p.spine))
            });
            let book_title = entry
                .as_ref()
                .map(|e| e.title.clone())
                .filter(|t| !t.trim().is_empty())
                .or_else(|| {
                    path.file_stem()
                        .map(|s| s.to_string_lossy().trim().to_owned())
                })
                .unwrap_or_else(|| "Untitled".to_owned());
            let existing = self.lt.store.link(book_id).cloned();
            let tab = if existing
                .as_ref()
                .is_some_and(|l| l.journey_id.is_some() || !l.media_id.is_empty())
            {
                ModalTab::Overview
            } else {
                ModalTab::Link
            };
            let initial_progress = match (existing.as_ref(), spine) {
                (Some(link), Some(sp)) => link.chapter_for_spine(sp),
                (Some(link), None) => link.last_posted_progress.unwrap_or(0),
                (None, Some(sp)) => (i64::from(sp) + i64::from(default_offset))
                    .clamp(0, i64::from(MAX_PROGRESS)) as u32,
                (None, None) => 0,
            };

            set_input(&self.lt.inputs.search_title, book_title.clone(), cx);
            set_input(&self.lt.inputs.search_author, "", cx);
            set_input(
                &self.lt.inputs.progress_num,
                initial_progress.to_string(),
                cx,
            );
            set_input(&self.lt.inputs.progress_comment, "", cx);
            set_input(&self.lt.inputs.suggest_name, book_title.clone(), cx);
            set_input(&self.lt.inputs.suggest_author, "", cx);
            set_input(&self.lt.inputs.suggest_chars, "", cx);
            set_input(&self.lt.inputs.suggest_main, "", cx);
            set_input(&self.lt.inputs.suggest_extra, "", cx);

            self.lt_populate_edit_inputs(existing.as_ref(), cx);
            let finish_initial =
                finish_prefill_for_link(existing.as_ref(), &self.lt.store.journeys);
            self.lt_reset_finish_inputs(&finish_initial, cx);

            self.lt.modal = Some(BookModalState {
                book_id: book_id.to_owned(),
                book_title: book_title.clone(),
                standalone_journey: None,
                current_spine: spine,
                default_offset,
                tab,
                preparing: true,
                metadata: BookMetadata {
                    title: book_title,
                    language: "zh-Hans",
                    ..Default::default()
                },
                edited_inputs: HashSet::new(),
                search_page: 1,
                search_busy: false,
                search_result: None,
                search_error: None,
                thumbs: HashMap::new(),
                thumbs_asked: HashSet::new(),
                posting_progress: false,
                progress_feedback: None,
                progress_cap_total: None,
                finish_initial_progress: finish_initial,
                finish_rating_half: None,
                finish_busy: false,
                finish_error: None,
                finish_cap_total: None,
                finish_done: None,
                edit_busy: false,
                edit_error: None,
                edit_conflict_progress: None,
                edit_return_tab: ModalTab::Overview,
                suggest_type: MediaType::WebNovel,
                suggest_language: "zh-Hans".to_owned(),
                suggest_region: String::new(),
                suggest_include_cover: false,
                prepared_cover: None,
                cover_preview: None,
                cover_error: None,
                suggest_busy: false,
                suggest_error: None,
                suggest_done: None,
                starting_media_id: None,
                start_error: None,
                confirm_unlink: false,
            });

            if let Some(worker) = &self.lt.worker {
                worker.send(Task::PrepareBook {
                    book_id: book_id.to_owned(),
                    path: path.to_path_buf(),
                    entry,
                });
                if self.lt.connected
                    && self.lt.store.journeys.is_empty()
                    && !self.lt.busy_journeys
                    && !self.lt.store.is_rate_limited_now()
                {
                    self.lt.busy_journeys = true;
                    worker.send(Task::ListJourneys);
                }
            }

            self.open_menu = None;
            self.home_cover_menu = None;
            self.book_export_open = false;
            self.active_modal = Some(ActiveModal::LastingTales);
            self.modal_epoch += 1;
            cx.notify();
        }

        /// Open the Finish Journey flow directly from an open journey in Settings
        /// (linked or unlinked).
        pub fn lt_open_finish_for_journey(
            &mut self,
            journey: Journey,
            linked: Option<(String, std::path::PathBuf)>,
            cx: &mut Context<Self>,
        ) {
            if let Some((bid, path)) = linked {
                self.lt_open_book(&bid, &path, None, cx);
                self.lt_switch_to_finish_tab(cx);
                return;
            }
            self.lt_ensure_ready();
            let finish_initial = finish_prefill_for_journey(&journey);
            self.lt_reset_finish_inputs(&finish_initial, cx);
            self.lt_populate_edit_inputs_from_counts(
                journey.character_count,
                journey.main_chapter_count,
                journey.extra_chapter_count,
                cx,
            );

            self.lt.modal = Some(BookModalState {
                book_id: String::new(),
                book_title: journey.title.clone(),
                standalone_journey: Some(journey),
                current_spine: None,
                default_offset: 1,
                tab: ModalTab::Finish,
                preparing: false,
                metadata: BookMetadata::default(),
                edited_inputs: HashSet::new(),
                search_page: 1,
                search_busy: false,
                search_result: None,
                search_error: None,
                thumbs: HashMap::new(),
                thumbs_asked: HashSet::new(),
                posting_progress: false,
                progress_feedback: None,
                progress_cap_total: None,
                finish_initial_progress: finish_initial,
                finish_rating_half: None,
                finish_busy: false,
                finish_error: None,
                finish_cap_total: None,
                finish_done: None,
                edit_busy: false,
                edit_error: None,
                edit_conflict_progress: None,
                edit_return_tab: ModalTab::Finish,
                suggest_type: MediaType::WebNovel,
                suggest_language: "zh-Hans".to_owned(),
                suggest_region: String::new(),
                suggest_include_cover: false,
                prepared_cover: None,
                cover_preview: None,
                cover_error: None,
                suggest_busy: false,
                suggest_error: None,
                suggest_done: None,
                starting_media_id: None,
                start_error: None,
                confirm_unlink: false,
            });
            self.open_menu = None;
            self.home_cover_menu = None;
            self.book_export_open = false;
            self.active_modal = Some(ActiveModal::LastingTales);
            self.modal_epoch += 1;
            cx.notify();
        }

        fn lt_reset_finish_inputs(&mut self, initial_progress: &str, cx: &mut Context<Self>) {
            set_input(
                &self.lt.inputs.finish_progress,
                initial_progress.to_owned(),
                cx,
            );
            set_input(&self.lt.inputs.finish_comment, "", cx);
            set_input(&self.lt.inputs.finish_review, "", cx);
        }

        fn lt_switch_to_finish_tab(&mut self, cx: &mut Context<Self>) {
            let prefill = {
                let Some(m) = &self.lt.modal else {
                    return;
                };
                if let Some(j) = &m.standalone_journey {
                    finish_prefill_for_journey(j)
                } else {
                    let link = self.lt.store.link(&m.book_id);
                    finish_prefill_for_link(link, &self.lt.store.journeys)
                }
            };
            self.lt_reset_finish_inputs(&prefill, cx);
            if let Some(m) = &mut self.lt.modal {
                m.finish_initial_progress = prefill;
                m.finish_rating_half = None;
                m.finish_busy = false;
                m.finish_error = None;
                m.finish_cap_total = None;
                m.finish_done = None;
                m.tab = ModalTab::Finish;
            }
            cx.notify();
        }

        fn lt_switch_to_edit_counts_tab(&mut self, return_tab: ModalTab, cx: &mut Context<Self>) {
            let counts = self.lt.modal.as_ref().and_then(|m| {
                if let Some(sj) = &m.standalone_journey {
                    let live = self
                        .lt
                        .store
                        .journeys
                        .iter()
                        .find(|j| j.journey_id == sj.journey_id)
                        .unwrap_or(sj);
                    Some((
                        live.character_count,
                        live.main_chapter_count,
                        live.extra_chapter_count,
                    ))
                } else if !m.book_id.is_empty() {
                    self.lt.store.link(&m.book_id).map(|l| {
                        let live = l.journey_id.as_deref().and_then(|jid| {
                            self.lt.store.journeys.iter().find(|j| j.journey_id == jid)
                        });
                        (
                            l.character_count
                                .or_else(|| live.and_then(|j| j.character_count)),
                            l.main_chapter_count
                                .or_else(|| live.and_then(|j| j.main_chapter_count)),
                            l.extra_chapter_count
                                .or_else(|| live.and_then(|j| j.extra_chapter_count)),
                        )
                    })
                } else {
                    None
                }
            });
            if let Some((chars, main, extra)) = counts {
                self.lt_populate_edit_inputs_from_counts(chars, main, extra, cx);
            } else {
                self.lt_populate_edit_inputs(None, cx);
            }
            if let Some(m) = &mut self.lt.modal {
                m.edited_inputs.remove("edit_chars");
                m.edited_inputs.remove("edit_main");
                m.edited_inputs.remove("edit_extra");
                m.edit_error = None;
                m.edit_conflict_progress = None;
                m.edit_return_tab = return_tab;
                m.tab = ModalTab::EditCounts;
            }
            cx.notify();
        }

        fn lt_populate_edit_inputs(&mut self, link: Option<&BookLink>, cx: &mut Context<Self>) {
            let live = link.and_then(|l| {
                l.journey_id
                    .as_deref()
                    .and_then(|jid| self.lt.store.journeys.iter().find(|j| j.journey_id == jid))
            });
            self.lt_populate_edit_inputs_from_counts(
                link.and_then(|l| l.character_count)
                    .or_else(|| live.and_then(|j| j.character_count)),
                link.and_then(|l| l.main_chapter_count)
                    .or_else(|| live.and_then(|j| j.main_chapter_count)),
                link.and_then(|l| l.extra_chapter_count)
                    .or_else(|| live.and_then(|j| j.extra_chapter_count)),
                cx,
            );
        }

        fn lt_populate_edit_inputs_from_counts(
            &mut self,
            character_count: Option<u32>,
            main_chapter_count: Option<u32>,
            extra_chapter_count: Option<u32>,
            cx: &mut Context<Self>,
        ) {
            let chars = character_count.map_or_else(String::new, |n| n.to_string());
            let main = main_chapter_count.map_or_else(String::new, |n| n.to_string());
            let extra = extra_chapter_count.map_or_else(String::new, |n| n.to_string());
            set_input(&self.lt.inputs.edit_chars, chars, cx);
            set_input(&self.lt.inputs.edit_main, main, cx);
            set_input(&self.lt.inputs.edit_extra, extra, cx);
        }

        pub fn lt_on_reader_close(&mut self, book_id: &str, spine: u32) {
            if self.store.settings.lastingtales.post_mode == LastingTalesPostMode::OnBookClose {
                self.lt_try_auto_post(book_id, spine);
            }
        }

        pub fn lt_on_chapter_change(&mut self, book_id: &str, spine: u32) {
            if self.store.settings.lastingtales.post_mode == LastingTalesPostMode::OnChapterFinish {
                self.lt_try_auto_post(book_id, spine);
            }
        }

        fn lt_try_auto_post(&mut self, book_id: &str, spine: u32) {
            self.lt_ensure_ready();
            if !self.lt.connected || self.lt.store.is_rate_limited_now() {
                return;
            }
            let Some(link) = self.lt.store.link(book_id) else {
                return;
            };
            let Some(journey_id) = link.journey_id.clone() else {
                return;
            };
            let chapter = link.chapter_for_spine(spine);
            if link.last_posted_progress == Some(chapter) {
                return;
            }
            if let Some(worker) = &self.lt.worker {
                worker.send(Task::PostProgress {
                    book_id: book_id.to_owned(),
                    journey_id,
                    progress: chapter,
                    comment: None,
                    automatic: true,
                });
            }
        }

        /// Poll background LastingTales worker events. Returns `true` when UI should repaint.
        pub fn poll_lastingtales(&mut self, cx: &mut Context<Self>) -> bool {
            self.lt_ensure_ready();
            let mut events = Vec::new();
            if let Some(worker) = &self.lt.worker {
                while let Ok(ev) = worker.try_recv() {
                    events.push(ev);
                }
            }
            let had_events = !events.is_empty();
            for ev in events {
                self.lt_handle_event(ev, cx);
            }
            // Refresh countdown while waiting for browser sign-in
            had_events || self.lt.signing_in
        }

        fn lt_handle_event(&mut self, ev: Event, cx: &mut Context<Self>) {
            match ev {
                Event::SessionProbed { connected, error } => {
                    self.lt.session_probed = true;
                    self.lt.connected = connected;
                    if let Some(e) = error {
                        self.lt.error = Some(e);
                    }
                    if connected
                        && self.store.settings.lastingtales.fetch_journeys_on_start
                        && !self.lt.startup_journeys_fetched
                        && !self.lt.busy_journeys
                        && !self.lt.store.is_rate_limited_now()
                        && let Some(worker) = &self.lt.worker
                    {
                        self.lt.startup_journeys_fetched = true;
                        self.lt.busy_journeys = true;
                        worker.send(Task::ListJourneys);
                    }
                }
                Event::OpenBrowser(url) => {
                    cx.open_url(&url);
                }
                Event::SignInFinished(res) => {
                    self.lt.signing_in = false;
                    self.lt.sign_in_started = None;
                    match res {
                        Ok(()) => {
                            self.lt.connected = true;
                            self.lt.error = None;
                            self.lt.status = Some("Connected to LastingTales.".to_owned());
                            self.push_toast("Connected to LastingTales", cx);
                            if !self.lt.store.is_rate_limited_now()
                                && let Some(worker) = &self.lt.worker
                            {
                                self.lt.busy_journeys = true;
                                worker.send(Task::ListJourneys);
                            }
                        }
                        Err(msg) => {
                            self.lt.error = Some(msg);
                        }
                    }
                }
                Event::Disconnected(res) => {
                    self.lt.connected = false;
                    self.lt.signing_in = false;
                    self.lt.sign_in_started = None;
                    self.lt.confirm_disconnect = false;
                    match res {
                        Ok(()) => {
                            self.lt.error = None;
                            self.lt.status = Some("Disconnected from LastingTales.".to_owned());
                            self.push_toast("Disconnected from LastingTales", cx);
                        }
                        Err(msg) => {
                            self.lt.error = Some(msg);
                        }
                    }
                }
                Event::JourneysLoaded(res) => {
                    self.lt.busy_journeys = false;
                    match res {
                        Ok(journeys) => {
                            self.lt.store.update_journeys(journeys);
                            let _ = self.lt.store.save();
                            self.lt.error = None;
                            if let Some(m) = &mut self.lt.modal
                                && let Some(sj) = &m.standalone_journey
                                && let Some(updated) = self
                                    .lt
                                    .store
                                    .journeys
                                    .iter()
                                    .find(|j| j.journey_id == sj.journey_id)
                                    .cloned()
                            {
                                m.standalone_journey = Some(updated);
                            }
                            if let Some(m) = &self.lt.modal
                                && m.tab != ModalTab::EditCounts
                                && !m.edited_inputs.contains("edit_chars")
                                && !m.edited_inputs.contains("edit_main")
                                && !m.edited_inputs.contains("edit_extra")
                            {
                                if let Some(sj) = m.standalone_journey.clone() {
                                    self.lt_populate_edit_inputs_from_counts(
                                        sj.character_count,
                                        sj.main_chapter_count,
                                        sj.extra_chapter_count,
                                        cx,
                                    );
                                } else if let Some(link) = self.lt.store.link(&m.book_id).cloned() {
                                    self.lt_populate_edit_inputs(Some(&link), cx);
                                }
                            }
                        }
                        Err(err) => {
                            self.lt_handle_api_error(&err);
                            self.lt.error = Some(err.user_message());
                        }
                    }
                }
                Event::SearchFinished { query_key, result } => {
                    let cur_title = self.lt.inputs.search_title.read(cx).value.clone();
                    let cur_author = self.lt.inputs.search_author.read(cx).value.clone();
                    let mut cover_tasks = Vec::new();
                    if let Some(m) = &mut self.lt.modal {
                        if query_key != (cur_title, cur_author, m.search_page) {
                            return;
                        }
                        m.search_busy = false;
                        match result {
                            Ok(resp) => {
                                m.search_error = None;
                                for r in &resp.results {
                                    if let Some(url) = &r.cover
                                        && m.thumbs_asked.insert(r.media_id.clone())
                                    {
                                        cover_tasks.push((r.media_id.clone(), url.clone()));
                                    }
                                }
                                m.search_result = Some(resp);
                            }
                            Err(err) => {
                                self.lt_handle_api_error(&err);
                                if let Some(m) = &mut self.lt.modal {
                                    m.search_error = Some(err.user_message());
                                }
                            }
                        }
                    }
                    if let Some(worker) = &self.lt.worker {
                        for (media_id, url) in cover_tasks {
                            worker.send(Task::FetchCoverThumb { media_id, url });
                        }
                    }
                }
                Event::JourneyStarted {
                    book_id,
                    media_id,
                    chapter_offset,
                    result,
                } => {
                    if let Some(m) = &mut self.lt.modal {
                        m.starting_media_id = None;
                    }
                    match result {
                        Ok(journey) => {
                            if let Some(bid) = book_id {
                                let mut link =
                                    self.lt.store.link(&bid).cloned().unwrap_or_else(|| {
                                        BookLink::from_journey(&journey, chapter_offset)
                                    });
                                link.apply_journey(&journey);
                                self.lt.store.set_link(bid.clone(), link.clone());
                                self.lt_populate_edit_inputs(Some(&link), cx);
                                if let Some(m) = &mut self.lt.modal
                                    && m.book_id == bid
                                {
                                    let chap = m
                                        .current_spine
                                        .map(|sp| link.chapter_for_spine(sp))
                                        .or(link.last_posted_progress)
                                        .unwrap_or(0);
                                    m.tab = ModalTab::Overview;
                                    m.start_error = None;
                                    m.progress_feedback =
                                        Some(Ok("Journey started on LastingTales.".to_owned()));
                                    set_input(&self.lt.inputs.progress_num, chap.to_string(), cx);
                                }
                            }
                            if !self
                                .lt
                                .store
                                .journeys
                                .iter()
                                .any(|j| j.journey_id == journey.journey_id)
                            {
                                self.lt.store.journeys.insert(0, journey);
                            }
                            let _ = self.lt.store.save();
                        }
                        Err(ApiError::Remote {
                            code: ApiErrorCode::JourneyAlreadyOpen { journey_id },
                            ..
                        }) => {
                            if let Some(bid) = book_id {
                                let existing_j = self
                                    .lt
                                    .store
                                    .journeys
                                    .iter()
                                    .find(|j| j.journey_id == journey_id || j.media_id == media_id)
                                    .cloned();
                                let link = if let Some(j) = existing_j {
                                    BookLink::from_journey(&j, chapter_offset)
                                } else {
                                    let (title, media_type) = self
                                        .lt
                                        .modal
                                        .as_ref()
                                        .and_then(|m| m.search_result.as_ref())
                                        .and_then(|sr| {
                                            sr.results.iter().find(|r| r.media_id == media_id)
                                        })
                                        .map(|r| (r.title.clone(), r.media_type))
                                        .unwrap_or_else(|| {
                                            (
                                                self.lt
                                                    .modal
                                                    .as_ref()
                                                    .map(|m| m.book_title.clone())
                                                    .unwrap_or_default(),
                                                MediaType::WebNovel,
                                            )
                                        });
                                    BookLink {
                                        media_id: media_id.clone(),
                                        journey_id: Some(journey_id.clone()),
                                        title,
                                        media_type,
                                        chapter_offset,
                                        ..Default::default()
                                    }
                                };
                                self.lt.store.set_link(bid.clone(), link.clone());
                                let _ = self.lt.store.save();
                                self.lt_populate_edit_inputs(Some(&link), cx);
                                if let Some(m) = &mut self.lt.modal
                                    && m.book_id == bid
                                {
                                    let chap = m
                                        .current_spine
                                        .map(|sp| link.chapter_for_spine(sp))
                                        .or(link.last_posted_progress)
                                        .unwrap_or(0);
                                    m.tab = ModalTab::Overview;
                                    m.start_error = None;
                                    m.progress_feedback = Some(Ok(
                                        "Connected to your existing open journey on LastingTales."
                                            .to_owned(),
                                    ));
                                    set_input(&self.lt.inputs.progress_num, chap.to_string(), cx);
                                }
                            }
                            if !self.lt.busy_journeys
                                && !self.lt.store.is_rate_limited_now()
                                && let Some(worker) = &self.lt.worker
                            {
                                self.lt.busy_journeys = true;
                                worker.send(Task::ListJourneys);
                            }
                        }
                        Err(err) => {
                            self.lt_handle_api_error(&err);
                            if let Some(m) = &mut self.lt.modal {
                                m.start_error = Some(err.user_message());
                            }
                        }
                    }
                }
                Event::JourneyPatched {
                    book_id,
                    journey_id,
                    result,
                } => {
                    if let Some(m) = &mut self.lt.modal {
                        m.edit_busy = false;
                    }
                    match result {
                        Ok(j) => {
                            let updated_link = if let Some(bid) = book_id.as_deref()
                                && let Some(link) = self.lt.store.link_mut(bid)
                            {
                                link.apply_journey(&j);
                                Some((bid.to_owned(), link.clone()))
                            } else {
                                None
                            };
                            if let Some(slot) = self
                                .lt
                                .store
                                .journeys
                                .iter_mut()
                                .find(|x| x.journey_id == journey_id)
                            {
                                *slot = j.clone();
                            }
                            let cur_finish_str = self
                                .lt
                                .inputs
                                .finish_progress
                                .read(cx)
                                .value
                                .trim()
                                .to_owned();
                            if let Some((bid, link)) = updated_link {
                                self.lt_populate_edit_inputs(Some(&link), cx);
                                let new_finish_prefill =
                                    finish_prefill_for_link(Some(&link), &self.lt.store.journeys);
                                let mut refresh_finish_input = false;
                                if let Some(m) = &mut self.lt.modal
                                    && m.book_id == bid
                                {
                                    let target_tab = m.edit_return_tab;
                                    if cur_finish_str.is_empty()
                                        || cur_finish_str == m.finish_initial_progress.trim()
                                    {
                                        m.finish_initial_progress = new_finish_prefill.clone();
                                        refresh_finish_input = true;
                                    }
                                    m.tab = target_tab;
                                    m.edit_error = None;
                                    m.edit_conflict_progress = None;
                                    m.progress_cap_total = None;
                                    m.finish_cap_total = None;
                                    m.finish_error = None;
                                    m.progress_feedback = Some(Ok(
                                        "Updated edition counts on LastingTales.".to_owned(),
                                    ));
                                }
                                if refresh_finish_input {
                                    set_input(
                                        &self.lt.inputs.finish_progress,
                                        new_finish_prefill,
                                        cx,
                                    );
                                }
                            } else if self.lt.modal.as_ref().is_some_and(|m| {
                                m.standalone_journey
                                    .as_ref()
                                    .is_some_and(|sj| sj.journey_id == journey_id)
                            }) {
                                self.lt_populate_edit_inputs_from_counts(
                                    j.character_count,
                                    j.main_chapter_count,
                                    j.extra_chapter_count,
                                    cx,
                                );
                                let new_finish_prefill = finish_prefill_for_journey(&j);
                                let mut refresh_finish_input = false;
                                if let Some(m) = &mut self.lt.modal {
                                    if cur_finish_str.is_empty()
                                        || cur_finish_str == m.finish_initial_progress.trim()
                                    {
                                        m.finish_initial_progress = new_finish_prefill.clone();
                                        refresh_finish_input = true;
                                    }
                                    m.standalone_journey = Some(j);
                                    m.tab = ModalTab::Finish;
                                    m.edit_error = None;
                                    m.edit_conflict_progress = None;
                                    m.finish_cap_total = None;
                                    m.finish_error = None;
                                }
                                if refresh_finish_input {
                                    set_input(
                                        &self.lt.inputs.finish_progress,
                                        new_finish_prefill,
                                        cx,
                                    );
                                }
                            }
                            let _ = self.lt.store.save();
                            self.push_toast("Updated LastingTales chapter counts", cx);
                        }
                        Err(err) => {
                            if matches!(
                                &err,
                                ApiError::Remote {
                                    code: ApiErrorCode::JourneyNotOpen,
                                    ..
                                }
                            ) {
                                // Finished and dropped journeys are managed on
                                // LastingTales only: unlink it here.
                                self.lt.store.clear_journey_id(&journey_id);
                                let _ = self.lt.store.save();
                                self.lt.error = Some(err.user_message());
                            } else {
                                self.lt_handle_api_error(&err);
                            }
                            let conflict_progress = match &err {
                                ApiError::Remote {
                                    code: ApiErrorCode::CountBelowProgress { progress },
                                    ..
                                } => *progress,
                                _ => None,
                            };
                            if let Some(m) = &mut self.lt.modal {
                                m.edit_error = Some(err.user_message());
                                m.edit_conflict_progress = conflict_progress;
                            }
                        }
                    }
                }
                Event::ProgressPosted {
                    book_id,
                    journey_id,
                    progress,
                    automatic,
                    result,
                } => {
                    if let Some(m) = &mut self.lt.modal
                        && m.book_id == book_id
                    {
                        m.posting_progress = false;
                    }
                    match result {
                        Ok(_) => {
                            if let Some(link) = self.lt.store.link_mut(&book_id) {
                                link.last_posted_progress = Some(progress);
                            }
                            if let Some(j) = self
                                .lt
                                .store
                                .journeys
                                .iter_mut()
                                .find(|j| j.journey_id == journey_id)
                            {
                                j.progress = Some(progress);
                            }
                            let _ = self.lt.store.save();
                            let msg = format!("Posted chapter {progress} to LastingTales.");
                            self.lt.status = Some(msg.clone());
                            self.push_toast(msg.clone(), cx);
                            if let Some(m) = &mut self.lt.modal
                                && m.book_id == book_id
                            {
                                m.progress_cap_total = None;
                                m.progress_feedback = Some(Ok(msg));
                                set_input(&self.lt.inputs.progress_comment, "", cx);
                            }
                        }
                        Err(ApiError::Remote {
                            code: ApiErrorCode::ProgressAboveTotal { total },
                            message,
                            ..
                        }) => {
                            if !automatic {
                                self.lt.error = Some(message.clone());
                                self.push_toast("Chapter exceeds journey total", cx);
                            }
                            if let Some(m) = &mut self.lt.modal
                                && m.book_id == book_id
                            {
                                m.progress_cap_total = total;
                                m.progress_feedback = Some(Err(message));
                            }
                        }
                        Err(ApiError::Remote {
                            code: ApiErrorCode::JourneyNotOpen,
                            message: msg,
                            ..
                        }) => {
                            // Finished and dropped journeys are managed on LastingTales
                            // only: unlink it here and show LastingTales' own message.
                            self.lt.store.clear_journey_id(&journey_id);
                            let _ = self.lt.store.save();
                            self.lt.error = Some(msg.clone());
                            self.push_toast("LastingTales journey is closed", cx);
                            if let Some(m) = &mut self.lt.modal
                                && m.book_id == book_id
                            {
                                m.progress_cap_total = None;
                                m.progress_feedback = Some(Err(msg));
                            }
                        }
                        Err(err) => {
                            self.lt_handle_api_error(&err);
                            let msg = err.user_message();
                            if !automatic {
                                self.lt.error = Some(msg.clone());
                            }
                            if let Some(m) = &mut self.lt.modal
                                && m.book_id == book_id
                            {
                                m.progress_cap_total = None;
                                m.progress_feedback = Some(Err(msg));
                            }
                        }
                    }
                }
                Event::JourneyFinished {
                    book_id,
                    journey_id,
                    progress,
                    result,
                } => {
                    if let Some(m) = &mut self.lt.modal {
                        m.finish_busy = false;
                    }
                    match result {
                        Ok(_) => {
                            if let Some(p) = progress {
                                for link in self.lt.store.links.values_mut() {
                                    if link.journey_id.as_deref() == Some(journey_id.as_str()) {
                                        link.last_posted_progress = Some(p);
                                    }
                                }
                            }
                            let title = book_id
                                .as_deref()
                                .and_then(|bid| self.lt.store.link(bid))
                                .map(|l| l.title.clone())
                                .or_else(|| {
                                    self.lt
                                        .store
                                        .journeys
                                        .iter()
                                        .find(|j| j.journey_id == journey_id)
                                        .map(|j| j.title.clone())
                                })
                                .or_else(|| {
                                    self.lt
                                        .modal
                                        .as_ref()
                                        .and_then(|m| m.standalone_journey.as_ref())
                                        .map(|j| j.title.clone())
                                })
                                .unwrap_or_else(|| "Journey".to_owned());
                            self.lt.store.clear_journey_id(&journey_id);
                            let _ = self.lt.store.save();
                            let msg = format!("Marked \"{title}\" as finished on LastingTales.");
                            self.lt.status = Some(msg.clone());
                            self.lt.error = None;
                            self.push_toast("Journey marked as finished", cx);
                            if let Some(m) = &mut self.lt.modal {
                                m.finish_error = None;
                                m.finish_cap_total = None;
                                m.finish_done = Some(msg);
                                m.progress_cap_total = None;
                            }
                        }
                        Err(ApiError::Remote {
                            code: ApiErrorCode::ProgressAboveTotal { total },
                            message,
                            ..
                        }) => {
                            self.lt.error = Some(message.clone());
                            if let Some(m) = &mut self.lt.modal {
                                m.finish_error = Some(message);
                                m.finish_cap_total = total;
                            }
                        }
                        Err(ApiError::Remote {
                            code: ApiErrorCode::JourneyNotOpen,
                            message,
                            ..
                        }) => {
                            self.lt.store.clear_journey_id(&journey_id);
                            let _ = self.lt.store.save();
                            self.lt.error = Some(message.clone());
                            self.push_toast("Journey was already closed", cx);
                            if let Some(m) = &mut self.lt.modal {
                                m.finish_error = Some(message);
                                m.finish_cap_total = None;
                            }
                            self.lt_refresh_journeys(cx);
                        }
                        Err(err) => {
                            self.lt_handle_api_error(&err);
                            let msg = err.user_message();
                            self.lt.error = Some(msg.clone());
                            if let Some(m) = &mut self.lt.modal {
                                m.finish_error = Some(msg);
                                m.finish_cap_total = None;
                            }
                        }
                    }
                }
                Event::TitleSuggested { book_id, result } => {
                    if let Some(m) = &mut self.lt.modal {
                        m.suggest_busy = false;
                    }
                    match result {
                        Ok(resp) => {
                            let suggested_name =
                                self.lt.inputs.suggest_name.read(cx).value.trim().to_owned();
                            if let Some(bid) = book_id {
                                let mut link =
                                    self.lt.store.link(&bid).cloned().unwrap_or_default();
                                link.pending_suggestion_id = Some(resp.id.clone());
                                if link.title.is_empty()
                                    && let Some(m) = &self.lt.modal
                                {
                                    link.title = suggested_name;
                                    link.media_type = m.suggest_type;
                                }
                                self.lt.store.set_link(bid, link);
                                let _ = self.lt.store.save();
                            }
                            if let Some(m) = &mut self.lt.modal {
                                m.suggest_error = None;
                                m.suggest_done = Some(resp);
                            }
                            self.push_toast("Title suggested to LastingTales", cx);
                        }
                        Err(err) => {
                            self.lt_handle_api_error(&err);
                            if let Some(m) = &mut self.lt.modal {
                                m.suggest_error = Some(err.user_message());
                            }
                        }
                    }
                }
                Event::BookPrepared {
                    book_id,
                    metadata,
                    cover,
                } => {
                    let Some(edited) = self
                        .lt
                        .modal
                        .as_ref()
                        .filter(|m| m.book_id == book_id)
                        .map(|m| m.edited_inputs.clone())
                    else {
                        return;
                    };
                    if !edited.contains("search_title")
                        && self.lt.inputs.search_title.read(cx).value.trim().is_empty()
                    {
                        set_input(&self.lt.inputs.search_title, metadata.title.clone(), cx);
                    }
                    if !edited.contains("search_author")
                        && self
                            .lt
                            .inputs
                            .search_author
                            .read(cx)
                            .value
                            .trim()
                            .is_empty()
                    {
                        set_input(&self.lt.inputs.search_author, metadata.author.clone(), cx);
                    }
                    if !edited.contains("suggest_name")
                        && self.lt.inputs.suggest_name.read(cx).value.trim().is_empty()
                    {
                        set_input(&self.lt.inputs.suggest_name, metadata.title.clone(), cx);
                    }
                    if !edited.contains("suggest_author")
                        && self
                            .lt
                            .inputs
                            .suggest_author
                            .read(cx)
                            .value
                            .trim()
                            .is_empty()
                    {
                        set_input(&self.lt.inputs.suggest_author, metadata.author.clone(), cx);
                    }
                    if !edited.contains("suggest_chars")
                        && self
                            .lt
                            .inputs
                            .suggest_chars
                            .read(cx)
                            .value
                            .trim()
                            .is_empty()
                        && let Some(c) = metadata.character_count
                    {
                        set_input(&self.lt.inputs.suggest_chars, c.to_string(), cx);
                    }
                    if !edited.contains("suggest_main")
                        && self.lt.inputs.suggest_main.read(cx).value.trim().is_empty()
                        && let Some(ch) = metadata.chapter_count
                    {
                        set_input(&self.lt.inputs.suggest_main, ch.to_string(), cx);
                    }
                    if !edited.contains("suggest_extra")
                        && self
                            .lt
                            .inputs
                            .suggest_extra
                            .read(cx)
                            .value
                            .trim()
                            .is_empty()
                        && let Some(ex) = metadata.extra_chapter_count
                    {
                        set_input(&self.lt.inputs.suggest_extra, ex.to_string(), cx);
                    }
                    if let Some(m) = &mut self.lt.modal {
                        m.preparing = false;
                        m.suggest_language = metadata.language.to_owned();
                        if let Some(first_spine) = metadata.first_main_spine {
                            m.default_offset = 1 - (first_spine as i32);
                        }
                        m.metadata = metadata;
                        match cover {
                            Some(Ok(prepared)) => {
                                m.cover_preview = decode_preview(&prepared.bytes);
                                m.prepared_cover = Some(prepared);
                                m.suggest_include_cover = true;
                                m.cover_error = None;
                            }
                            Some(Err(e)) => {
                                m.cover_error = Some(e);
                            }
                            None => {}
                        }
                    }
                }
                Event::CoverFilePrepared(res) => {
                    if let Some(m) = &mut self.lt.modal {
                        match res {
                            Ok(prepared) => {
                                m.cover_preview = decode_preview(&prepared.bytes);
                                m.prepared_cover = Some(prepared);
                                m.suggest_include_cover = true;
                                m.cover_error = None;
                            }
                            Err(e) => {
                                m.cover_error = Some(e);
                            }
                        }
                    }
                }
                Event::CoverThumb { media_id, image } => {
                    if let Some(m) = &mut self.lt.modal {
                        let handle = image.map(rgba_to_render_image);
                        m.thumbs.insert(media_id, handle);
                    }
                }
            }
        }

        fn lt_handle_api_error(&mut self, err: &ApiError) {
            if is_session_ended(err) {
                self.lt.connected = false;
                self.lt.status = None;
                self.lt.error = Some(err.user_message());
            } else if matches!(
                err,
                ApiError::Remote {
                    code: ApiErrorCode::MonthlyLimitReached,
                    ..
                }
            ) {
                self.lt.store.mark_rate_limited_now();
                let _ = self.lt.store.save();
            }
        }

        pub fn lt_start_sign_in(&mut self, cx: &mut Context<Self>) {
            self.lt_ensure_ready();
            if let Some(worker) = &self.lt.worker {
                self.lt.signing_in = true;
                self.lt.sign_in_started = Some(Instant::now());
                self.lt.error = None;
                self.lt.status = None;
                worker.send(Task::StartSignIn);
                cx.notify();
            }
        }

        pub fn lt_cancel_sign_in(&mut self, cx: &mut Context<Self>) {
            if let Some(worker) = &self.lt.worker {
                worker.cancel_sign_in();
            }
            self.lt.signing_in = false;
            self.lt.sign_in_started = None;
            self.lt.status = Some("Sign-in cancelled.".to_owned());
            cx.notify();
        }

        pub fn lt_disconnect(&mut self, cx: &mut Context<Self>) {
            if let Some(worker) = &self.lt.worker {
                worker.send(Task::Disconnect);
            }
            cx.notify();
        }

        pub fn lt_refresh_journeys(&mut self, cx: &mut Context<Self>) {
            self.lt_ensure_ready();
            if !self.lt.busy_journeys
                && !self.lt.store.is_rate_limited_now()
                && let Some(worker) = &self.lt.worker
            {
                self.lt.busy_journeys = true;
                self.lt.error = None;
                worker.send(Task::ListJourneys);
                cx.notify();
            }
        }

        pub fn lt_trigger_search(&mut self, page: u32, cx: &mut Context<Self>) {
            let title = self.lt.inputs.search_title.read(cx).value.clone();
            let author = self.lt.inputs.search_author.read(cx).value.clone();
            if title.trim().is_empty() && author.trim().is_empty() {
                if let Some(m) = &mut self.lt.modal {
                    m.search_error = Some("Enter a title or author to search.".to_owned());
                }
                cx.notify();
                return;
            }
            if self.lt.store.is_rate_limited_now() {
                return;
            }
            if let Some(m) = &mut self.lt.modal {
                m.search_page = page.max(1);
                m.search_busy = true;
                m.search_error = None;
            }
            if let Some(worker) = &self.lt.worker {
                worker.send(Task::Search {
                    title,
                    author,
                    page: page.max(1),
                });
            }
            cx.notify();
        }

        pub fn lt_attach_existing_journey(
            &mut self,
            book_id: String,
            journey: Journey,
            chapter_offset: i32,
            cx: &mut Context<Self>,
        ) {
            let link = BookLink::from_journey(&journey, chapter_offset);
            self.lt.store.set_link(book_id.clone(), link.clone());
            let _ = self.lt.store.save();
            self.lt_populate_edit_inputs(Some(&link), cx);
            if let Some(m) = &mut self.lt.modal
                && m.book_id == book_id
            {
                let chap = m
                    .current_spine
                    .map(|sp| link.chapter_for_spine(sp))
                    .or(link.last_posted_progress)
                    .unwrap_or(0);
                m.tab = ModalTab::Overview;
                m.progress_feedback = Some(Ok("Linked to open LastingTales journey.".to_owned()));
                set_input(&self.lt.inputs.progress_num, chap.to_string(), cx);
            }
            cx.notify();
        }

        pub fn lt_start_journey_for_modal(&mut self, media_id: String, cx: &mut Context<Self>) {
            let Some(m) = &mut self.lt.modal else {
                return;
            };
            let book_id = m.book_id.clone();
            let offset = self
                .lt
                .store
                .link(&book_id)
                .map_or(m.default_offset, |l| l.chapter_offset);
            m.starting_media_id = Some(media_id.clone());
            m.start_error = None;
            if let Some(worker) = &self.lt.worker {
                worker.send(Task::StartJourney {
                    book_id: Some(book_id),
                    media_id,
                    chapter_offset: offset,
                });
            }
            cx.notify();
        }

        pub fn lt_submit_progress(&mut self, cx: &mut Context<Self>) {
            let raw_num = self.lt.inputs.progress_num.read(cx).value.trim().to_owned();
            let comment_raw = self
                .lt
                .inputs
                .progress_comment
                .read(cx)
                .value
                .trim()
                .to_owned();
            let progress = match raw_num.parse::<u32>() {
                Ok(n) if n <= MAX_PROGRESS => n,
                _ => {
                    if let Some(m) = &mut self.lt.modal {
                        m.progress_feedback = Some(Err(format!(
                            "Chapter must be a whole number from 0 to {MAX_PROGRESS}."
                        )));
                    }
                    cx.notify();
                    return;
                }
            };
            if comment_raw.chars().count() > MAX_COMMENT_CHARS {
                if let Some(m) = &mut self.lt.modal {
                    m.progress_feedback = Some(Err(format!(
                        "Comment must be at most {MAX_COMMENT_CHARS} characters."
                    )));
                }
                cx.notify();
                return;
            }
            let Some(book_id) = self.lt.modal.as_ref().map(|m| m.book_id.clone()) else {
                return;
            };
            let Some(journey_id) = self
                .lt
                .store
                .link(&book_id)
                .and_then(|l| l.journey_id.clone())
            else {
                return;
            };
            if let Some(m) = &mut self.lt.modal {
                m.posting_progress = true;
                m.progress_feedback = None;
                m.progress_cap_total = None;
            }
            if let Some(worker) = &self.lt.worker {
                worker.send(Task::PostProgress {
                    book_id,
                    journey_id,
                    progress,
                    comment: (!comment_raw.is_empty()).then_some(comment_raw),
                    automatic: false,
                });
            }
            cx.notify();
        }

        pub fn lt_submit_finish(&mut self, cx: &mut Context<Self>) {
            let raw_prog = self
                .lt
                .inputs
                .finish_progress
                .read(cx)
                .value
                .trim()
                .to_owned();
            let comment_raw = self
                .lt
                .inputs
                .finish_comment
                .read(cx)
                .value
                .trim()
                .to_owned();
            let review_raw = self
                .lt
                .inputs
                .finish_review
                .read(cx)
                .value
                .trim()
                .to_owned();

            let Some((book_id, journey_id, initial_prog, rating_half)) =
                self.lt.modal.as_ref().and_then(|m| {
                    let jid = if let Some(sj) = &m.standalone_journey {
                        Some(sj.journey_id.clone())
                    } else {
                        self.lt
                            .store
                            .link(&m.book_id)
                            .and_then(|l| l.journey_id.clone())
                    }?;
                    let bid = (!m.book_id.is_empty()).then(|| m.book_id.clone());
                    Some((
                        bid,
                        jid,
                        m.finish_initial_progress.clone(),
                        m.finish_rating_half,
                    ))
                })
            else {
                return;
            };

            // Omit `progress` when left blank or unchanged from the prefill so
            // LastingTales's "never moves backwards" default applies.
            let progress = if raw_prog.is_empty() || raw_prog == initial_prog.trim() {
                None
            } else {
                match raw_prog.parse::<u32>() {
                    Ok(n) if n <= MAX_PROGRESS => Some(n),
                    _ => {
                        if let Some(m) = &mut self.lt.modal {
                            m.finish_error = Some(format!(
                                "Final chapter must be a whole number from 0 to {MAX_PROGRESS}."
                            ));
                            m.finish_cap_total = None;
                        }
                        cx.notify();
                        return;
                    }
                }
            };

            if comment_raw.chars().count() > MAX_COMMENT_CHARS {
                if let Some(m) = &mut self.lt.modal {
                    m.finish_error = Some(format!(
                        "Note must be at most {MAX_COMMENT_CHARS} characters."
                    ));
                    m.finish_cap_total = None;
                }
                cx.notify();
                return;
            }
            if review_raw.chars().count() > MAX_REVIEW_CHARS {
                if let Some(m) = &mut self.lt.modal {
                    m.finish_error = Some(format!(
                        "Review must be at most {MAX_REVIEW_CHARS} characters."
                    ));
                    m.finish_cap_total = None;
                }
                cx.notify();
                return;
            }

            let request = FinishJourneyRequest {
                progress,
                comment: (!comment_raw.is_empty()).then_some(comment_raw),
                rating_half_stars: rating_half,
                review: (!review_raw.is_empty()).then_some(review_raw),
            };

            if let Some(m) = &mut self.lt.modal {
                m.finish_busy = true;
                m.finish_error = None;
                m.finish_cap_total = None;
            }
            if let Some(worker) = &self.lt.worker {
                worker.send(Task::FinishJourney {
                    book_id,
                    journey_id,
                    request,
                });
            }
            cx.notify();
        }

        pub fn lt_submit_patch(&mut self, cx: &mut Context<Self>) {
            let chars = self.lt.inputs.edit_chars.read(cx).value.clone();
            let main = self.lt.inputs.edit_main.read(cx).value.clone();
            let extra = self.lt.inputs.edit_extra.read(cx).value.clone();
            let Some((book_id, journey_id)) = self.lt.modal.as_ref().and_then(|m| {
                let jid = if let Some(sj) = &m.standalone_journey {
                    Some(sj.journey_id.clone())
                } else {
                    self.lt
                        .store
                        .link(&m.book_id)
                        .and_then(|l| l.journey_id.clone())
                }?;
                let bid = (!m.book_id.is_empty()).then(|| m.book_id.clone());
                Some((bid, jid))
            }) else {
                return;
            };
            let patch = match parse_patch_form(&chars, &main, &extra) {
                Ok(p) => p,
                Err(msg) => {
                    if let Some(m) = &mut self.lt.modal {
                        m.edit_error = Some(msg);
                    }
                    cx.notify();
                    return;
                }
            };
            if let Some(m) = &mut self.lt.modal {
                m.edit_busy = true;
                m.edit_error = None;
                m.edit_conflict_progress = None;
            }
            if let Some(worker) = &self.lt.worker {
                worker.send(Task::PatchJourney {
                    book_id,
                    journey_id,
                    patch,
                });
            }
            cx.notify();
        }

        pub fn lt_submit_suggestion(&mut self, cx: &mut Context<Self>) {
            let name = self.lt.inputs.suggest_name.read(cx).value.trim().to_owned();
            let author_raw = self
                .lt
                .inputs
                .suggest_author
                .read(cx)
                .value
                .trim()
                .to_owned();
            let chars_raw = self.lt.inputs.suggest_chars.read(cx).value.clone();
            let main_raw = self.lt.inputs.suggest_main.read(cx).value.clone();
            let extra_raw = self.lt.inputs.suggest_extra.read(cx).value.clone();

            let built = (|| -> Result<(String, SuggestionRequest), String> {
                let m = self.lt.modal.as_ref().ok_or("No book open")?;
                if name.is_empty() {
                    return Err("Enter a title.".to_owned());
                }
                if name.chars().count() > MAX_TITLE_CHARS {
                    return Err(format!(
                        "Title must be at most {MAX_TITLE_CHARS} characters."
                    ));
                }
                if author_raw.chars().count() > MAX_AUTHOR_CHARS {
                    return Err(format!(
                        "Author must be at most {MAX_AUTHOR_CHARS} characters."
                    ));
                }
                let req = SuggestionRequest {
                    media_type: m.suggest_type,
                    name,
                    language: m.suggest_language.clone(),
                    author: (!author_raw.is_empty()).then_some(author_raw),
                    region: (!m.suggest_region.trim().is_empty())
                        .then(|| m.suggest_region.trim().to_owned()),
                    character_count: parse_optional_count("Character count", &chars_raw)?,
                    main_chapter_count: parse_optional_count("Main chapters", &main_raw)?,
                    extra_chapter_count: parse_optional_count("Extra chapters", &extra_raw)?,
                    cover: if m.suggest_include_cover {
                        m.prepared_cover.clone()
                    } else {
                        None
                    },
                };
                Ok((m.book_id.clone(), req))
            })();

            match built {
                Ok((book_id, request)) => {
                    if let Some(m) = &mut self.lt.modal {
                        m.suggest_busy = true;
                        m.suggest_error = None;
                    }
                    if let Some(worker) = &self.lt.worker {
                        worker.send(Task::SuggestTitle {
                            book_id: Some(book_id),
                            request,
                        });
                    }
                }
                Err(msg) => {
                    if let Some(m) = &mut self.lt.modal {
                        m.suggest_error = Some(msg);
                    }
                }
            }
            cx.notify();
        }

        pub fn lt_pick_cover_file(&mut self, cx: &mut Context<Self>) {
            let worker_tx = self.lt.worker.is_some();
            if !worker_tx {
                return;
            }
            cx.spawn(async move |this, cx| {
                let picked = cx
                    .background_executor()
                    .spawn(async {
                        rfd::FileDialog::new()
                            .add_filter("Images", &["jpg", "jpeg", "webp", "png"])
                            .pick_file()
                    })
                    .await;
                if let Some(path) = picked {
                    let _ = this.update(cx, |app, cx| {
                        if let Some(worker) = &app.lt.worker {
                            worker.send(Task::PrepareCoverFile { path });
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    fn decode_preview(bytes: &[u8]) -> Option<Arc<RenderImage>> {
        let img = image::load_from_memory(bytes).ok()?;
        let thumb = img.thumbnail(96, 136).to_rgba8();
        Some(rgba_to_render_image(thumb))
    }

    fn parse_optional_count(label: &str, raw: &str) -> Result<Option<u32>, String> {
        let t = raw.trim();
        if t.is_empty() {
            return Ok(None);
        }
        let val: u32 = t
            .parse()
            .map_err(|_| format!("{label} must be a whole number from 0 to {MAX_COUNT_VALUE}."))?;
        if val > MAX_COUNT_VALUE {
            return Err(format!(
                "{label} must be a whole number from 0 to {MAX_COUNT_VALUE}."
            ));
        }
        Ok(Some(val))
    }

    fn parse_patch_form(
        chars: &str,
        main_ch: &str,
        extra_ch: &str,
    ) -> Result<PatchJourneyRequest, String> {
        Ok(PatchJourneyRequest {
            character_count: Some(parse_optional_count("Character count", chars)?),
            main_chapter_count: Some(parse_optional_count("Main chapters", main_ch)?),
            extra_chapter_count: Some(parse_optional_count("Extra chapters", extra_ch)?),
        })
    }

    // -------------------------------------------------------------------------
    // Settings → LastingTales page
    // -------------------------------------------------------------------------

    pub fn render_settings_lastingtales(
        app: &YeduApp,
        th: &YeduTheme,
        cx: &mut Context<YeduApp>,
    ) -> Div {
        let lt = &app.lt;
        let rate_limited = lt.store.is_rate_limited_now();
        let post_mode = app.store.settings.lastingtales.post_mode;
        let fetch_on_start = app.store.settings.lastingtales.fetch_journeys_on_start;

        // Hero connection card
        let badge_box = div()
            .w(th.sz(44.0))
            .h(th.sz(44.0))
            .flex_none()
            .rounded(px(12.0))
            .bg(linear_gradient(
                135.0,
                linear_color_stop(with_alpha(th.mauve, if th.dark { 0.24 } else { 0.16 }), 0.0),
                linear_color_stop(
                    with_alpha(th.lavender, if th.dark { 0.16 } else { 0.10 }),
                    1.0,
                ),
            ))
            .border_1()
            .border_color(with_alpha(th.mauve, 0.35))
            .flex()
            .items_center()
            .justify_center()
            .child(lt_icon(24.0, th.mauve_ink));

        let status_pill = if lt.signing_in {
            pill_badge("Connecting…", th.yellow, th.yellow_ink, th.dark)
        } else if lt.connected {
            pill_badge("Connected", th.green, th.green_ink, th.dark)
        } else {
            pill_badge("Not connected", th.surface1, th.muted, th.dark)
        };

        let mut action_row = div().flex().items_center().gap(px(8.0));
        if lt.signing_in {
            let remaining = lt
                .sign_in_started
                .map(|t0| SIGN_IN_TIMEOUT.saturating_sub(t0.elapsed()).as_secs())
                .unwrap_or(0);
            action_row = action_row
                .child(
                    div()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.yellow_ink)
                        .child(format!("{}:{:02} left", remaining / 60, remaining % 60)),
                )
                .child(
                    button(
                        "lt-signin-cancel",
                        "Cancel",
                        Some(Icon::X),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(30.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lt_cancel_sign_in(cx);
                    })),
                );
        } else if lt.connected {
            if lt.confirm_disconnect {
                action_row = action_row
                    .child(
                        button(
                            "lt-disconnect-yes",
                            "Confirm disconnect",
                            None,
                            ButtonVariant::Danger,
                            false,
                            th,
                        )
                        .h(th.sz(30.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.lt_disconnect(cx);
                        })),
                    )
                    .child(
                        button(
                            "lt-disconnect-no",
                            "Cancel",
                            None,
                            ButtonVariant::Secondary,
                            false,
                            th,
                        )
                        .h(th.sz(30.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.lt.confirm_disconnect = false;
                            cx.notify();
                        })),
                    );
            } else {
                action_row = action_row.child(
                    button(
                        "lt-disconnect-ask",
                        "Disconnect",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(30.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lt.confirm_disconnect = true;
                        cx.notify();
                    })),
                );
            }
        } else {
            action_row = action_row.child(
                button(
                    "lt-connect-btn",
                    "Connect LastingTales",
                    None,
                    ButtonVariant::Primary,
                    !lt.session_probed,
                    th,
                )
                .h(th.sz(32.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.lt_start_sign_in(cx);
                })),
            );
        }

        let mut hero = card(th)
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(badge_box)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(th.sz(15.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(th.text)
                                                    .child("LastingTales Reading Log"),
                                            )
                                            .child(status_pill),
                                    )
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12.0 / 16.0))
                                            .text_color(th.muted)
                                            .child("Link books, track journeys, edit chapter counts & suggest missing titles."),
                                    ),
                            ),
                    )
                    .child(action_row),
            )
            .child(
                div()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(th.hairline)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(th.muted)
                            .child(format!(
                                "Refresh token stored {}. Access tokens stay in memory only.",
                                hanstat::secret::where_kept()
                            )),
                    )
                    .child(
                        button(
                            "lt-open-integration",
                            "Connected apps & usage ↗",
                            None,
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(26.0))
                        .px(px(10.0))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.open_url(INTEGRATION_URL);
                        })),
                    ),
            );

        if let Some(status) = &lt.status {
            hero = hero.child(status_banner(status, th.green, th.green_ink, th.dark));
        }
        if let Some(err) = &lt.error {
            hero = hero.child(status_banner(err, th.yellow, th.yellow_ink, th.dark));
        }
        if rate_limited {
            hero = hero.child(status_banner(
                "Monthly API limit reached (1,000 requests/month UTC). Requests are paused until next month.",
                th.red,
                th.red_ink,
                th.dark,
            ));
        }

        // Progress posting preferences card
        let mode_desc = match post_mode {
            LastingTalesPostMode::Manual => {
                "Only posts when you click Post Progress inside a book's LastingTales window. Uses zero quota automatically."
            }
            LastingTalesPostMode::OnBookClose => {
                "Posts once when you close the reader if your chapter changed — combines a whole reading session into 1 request."
            }
            LastingTalesPostMode::OnChapterFinish => {
                "Posts each time you move to a new chapter in a linked book. Uses 1 of your 1,000 monthly requests per chapter."
            }
        };

        let posting_card = card(th)
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(kicker("PROGRESS POSTING", th.muted))
            .child(
                segmented_track(th)
                    .child(
                        segmented_item(
                            "lt-mode-manual",
                            "Manual only",
                            post_mode == LastingTalesPostMode::Manual,
                            th,
                        )
                        .flex_1()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.settings.lastingtales.post_mode =
                                LastingTalesPostMode::Manual;
                            let _ = this.store.settings.save();
                            crate::sync_backend::touch_sync_settings(&["lastingtales"]);
                            cx.notify();
                        })),
                    )
                    .child(
                        segmented_item(
                            "lt-mode-close",
                            "On reader close",
                            post_mode == LastingTalesPostMode::OnBookClose,
                            th,
                        )
                        .flex_1()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.settings.lastingtales.post_mode =
                                LastingTalesPostMode::OnBookClose;
                            let _ = this.store.settings.save();
                            crate::sync_backend::touch_sync_settings(&["lastingtales"]);
                            cx.notify();
                        })),
                    )
                    .child(
                        segmented_item(
                            "lt-mode-chapter",
                            "On chapter change",
                            post_mode == LastingTalesPostMode::OnChapterFinish,
                            th,
                        )
                        .flex_1()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.settings.lastingtales.post_mode =
                                LastingTalesPostMode::OnChapterFinish;
                            let _ = this.store.settings.save();
                            crate::sync_backend::touch_sync_settings(&["lastingtales"]);
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .text_size(gpui::rems(12.0 / 16.0))
                    .text_color(th.subtext1)
                    .child(mode_desc),
            )
            .child(
                div()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(th.hairline)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(13.0 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.text)
                                    .child("Fetch open journeys on startup"),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .text_color(th.muted)
                                    .child("Makes one GET /journeys call when Yedu launches (never polled on a timer)."),
                            ),
                    )
                    .child(
                        toggle_switch("lt-fetch-start", fetch_on_start, th).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.store.settings.lastingtales.fetch_journeys_on_start =
                                    !this.store.settings.lastingtales.fetch_journeys_on_start;
                                let _ = this.store.settings.save();
                                crate::sync_backend::touch_sync_settings(&["lastingtales"]);
                                cx.notify();
                            },
                        )),
                    ),
            );

        let mut root = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(hero)
            .child(posting_card);

        // Open journeys list card
        if lt.connected {
            let mut j_card = card(th).p(px(18.0)).flex().flex_col().gap(px(12.0)).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(kicker("OPEN JOURNEYS", th.muted))
                            .child(pill_badge(
                                lt.store.journeys.len().to_string(),
                                th.mauve,
                                th.mauve_ink,
                                th.dark,
                            )),
                    )
                    .child(
                        button(
                            "lt-settings-refresh-j",
                            if lt.busy_journeys {
                                "Refreshing…"
                            } else {
                                "Refresh"
                            },
                            Some(Icon::ArrowClockwise),
                            ButtonVariant::Secondary,
                            lt.busy_journeys || rate_limited,
                            th,
                        )
                        .h(th.sz(26.0))
                        .px(px(10.0))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.lt_refresh_journeys(cx);
                        })),
                    ),
            );

            if lt.store.journeys.is_empty() {
                j_card = j_card.child(
                    div()
                        .p(px(14.0))
                        .rounded(px(10.0))
                        .bg(th.mantle)
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.muted)
                        .child("No open journeys cached yet. Click Refresh to fetch your open books and web novels."),
                );
            } else {
                for (ji, j) in lt.store.journeys.iter().enumerate() {
                    let linked_entry = lt
                        .store
                        .links
                        .iter()
                        .find(|(_, l)| l.journey_id.as_deref() == Some(j.journey_id.as_str()))
                        .and_then(|(bid, _)| app.store.history.find(bid))
                        .map(|e| (e.id.clone(), e.path.clone(), e.title.clone()));

                    let prog_val = j.progress.unwrap_or(0);
                    let frac = j
                        .total
                        .filter(|&t| t > 0)
                        .map(|t| (prog_val as f32 / t as f32).clamp(0.0, 1.0));
                    let prog_text = match (j.progress, j.total) {
                        (Some(p), Some(t)) => {
                            format!("Ch. {} / {}", fmt_int(u64::from(p)), fmt_int(u64::from(t)))
                        }
                        (Some(p), None) => format!("Ch. {}", fmt_int(u64::from(p))),
                        (None, Some(t)) => format!("0 / {}", fmt_int(u64::from(t))),
                        (None, None) => "Not started".to_owned(),
                    };

                    let mut row = div()
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .bg(th.mantle)
                        .border_1()
                        .border_color(th.hairline)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(gpui::rems(13.5 / 16.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(th.text)
                                                .truncate()
                                                .child(j.title.clone()),
                                        )
                                        .child(pill_badge(
                                            j.media_type.label(),
                                            th.blue,
                                            th.blue_ink,
                                            th.dark,
                                        ))
                                        .child(pill_badge(
                                            j.status.label(),
                                            th.teal,
                                            th.teal_ink,
                                            th.dark,
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(th.subtext1)
                                        .child(prog_text),
                                ),
                        );

                    if let Some(f) = frac {
                        row = row.child(progress_bar(f, 5.0, th.mauve, th.lavender, th));
                    }

                    let mut footer = div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(gpui::rems(11.5 / 16.0))
                                .text_color(th.muted)
                                .child(format!("Started {}", j.started_on)),
                        );

                    let mut right_actions = div().flex().items_center().gap(px(6.0));
                    let j_finish = j.clone();
                    let linked_for_finish = linked_entry
                        .as_ref()
                        .map(|(bid, path, _)| (bid.clone(), path.clone()));

                    if let Some((bid, path, btitle)) = linked_entry {
                        right_actions = right_actions
                            .child(pill_badge(
                                format!("Linked · {btitle}"),
                                th.green,
                                th.green_ink,
                                th.dark,
                            ))
                            .child(
                                button(
                                    ("lt-open-linked", ji),
                                    "Manage",
                                    None,
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(9.0))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.lt_open_book(&bid, &path, None, cx);
                                    },
                                )),
                            );
                    }

                    right_actions = right_actions.child(
                        button(
                            ("lt-finish-open", ji),
                            "Finish",
                            Some(Icon::CheckCircle),
                            ButtonVariant::Secondary,
                            rate_limited,
                            th,
                        )
                        .h(th.sz(24.0))
                        .px(px(9.0))
                        .text_size(gpui::rems(11.0 / 16.0))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.lt_open_finish_for_journey(
                                j_finish.clone(),
                                linked_for_finish.clone(),
                                cx,
                            );
                        })),
                    );

                    footer = footer.child(right_actions);

                    row = row.child(footer);
                    j_card = j_card.child(row);
                }
            }
            root = root.child(j_card);
        }

        root
    }

    // -------------------------------------------------------------------------
    // Per-book LastingTales Modal
    // -------------------------------------------------------------------------

    pub fn render_lastingtales_modal(
        app: &YeduApp,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<YeduApp>,
    ) -> Div {
        let Some(m) = &app.lt.modal else {
            return div();
        };
        let existing_link = (!m.book_id.is_empty())
            .then(|| app.lt.store.link(&m.book_id).cloned())
            .flatten();
        let is_standalone = m.standalone_journey.is_some();
        let has_link = existing_link
            .as_ref()
            .is_some_and(|l| l.journey_id.is_some() || !l.media_id.is_empty());
        let has_active_journey = if let Some(sj) = &m.standalone_journey {
            app.lt
                .store
                .journeys
                .iter()
                .any(|j| j.journey_id == sj.journey_id)
        } else {
            existing_link
                .as_ref()
                .is_some_and(|l| l.journey_id.is_some())
        };

        // Modal Header with bespoke LastingTales icon
        let header = div()
            .px(px(20.0))
            .py(px(14.0))
            .bg(th.mantle)
            .border_b_1()
            .border_color(th.hairline)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(11.0))
                    .min_w_0()
                    .child(
                        div()
                            .w(th.sz(34.0))
                            .h(th.sz(34.0))
                            .flex_none()
                            .rounded(px(9.0))
                            .bg(with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 }))
                            .border_1()
                            .border_color(with_alpha(th.mauve, 0.32))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(lt_icon(19.0, th.mauve_ink)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(th.sz(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child("LastingTales"),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(th.muted)
                                    .truncate()
                                    .child(m.book_title.clone()),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when(app.lt.connected, |d| {
                        d.child(
                            button(
                                "lt-modal-settings",
                                "Settings",
                                Some(Icon::Gear),
                                ButtonVariant::Ghost,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(px(10.0))
                            .text_size(gpui::rems(12.0 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_settings(SettingsPage::LastingTales, cx);
                            })),
                        )
                    })
                    .child(
                        button(
                            "lt-modal-close",
                            "",
                            Some(Icon::X),
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .w(th.sz(28.0))
                        .h(th.sz(28.0))
                        .px(px(0.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.active_modal = None;
                            cx.notify();
                        })),
                    ),
            );

        // Mode switcher bar when connected
        let tab_bar =
            (app.lt.connected && !(is_standalone && m.finish_done.is_some())).then(|| {
                let mut track = segmented_track(th);
                if !is_standalone && has_link {
                    track = track.child(
                        segmented_item(
                            "lt-tab-overview",
                            "Journey",
                            m.tab == ModalTab::Overview,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(m) = &mut this.lt.modal {
                                m.tab = ModalTab::Overview;
                            }
                            cx.notify();
                        })),
                    );
                }
                if has_active_journey || m.tab == ModalTab::Finish {
                    track = track.child(
                        segmented_item("lt-tab-finish", "Finish", m.tab == ModalTab::Finish, th)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this
                                    .lt
                                    .modal
                                    .as_ref()
                                    .is_some_and(|m| m.tab != ModalTab::Finish)
                                {
                                    this.lt_switch_to_finish_tab(cx);
                                }
                            })),
                    );
                }
                if has_active_journey && m.finish_done.is_none() {
                    track = track.child(
                        segmented_item(
                            "lt-tab-counts",
                            "Edit Counts",
                            m.tab == ModalTab::EditCounts,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let ret = this.lt.modal.as_ref().map_or(ModalTab::Overview, |m| {
                                if m.standalone_journey.is_some() || m.tab == ModalTab::Finish {
                                    ModalTab::Finish
                                } else {
                                    ModalTab::Overview
                                }
                            });
                            this.lt_switch_to_edit_counts_tab(ret, cx);
                        })),
                    );
                }
                if !is_standalone {
                    track = track
                        .child(
                            segmented_item(
                                "lt-tab-link",
                                if has_link {
                                    "Change Link"
                                } else {
                                    "Search & Link"
                                },
                                m.tab == ModalTab::Link,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(m) = &mut this.lt.modal {
                                    m.tab = ModalTab::Link;
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "lt-tab-suggest",
                                "Suggest Title",
                                m.tab == ModalTab::Suggest,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(m) = &mut this.lt.modal {
                                    m.tab = ModalTab::Suggest;
                                    m.suggest_done = None;
                                    m.suggest_error = None;
                                }
                                cx.notify();
                            })),
                        );
                }

                div()
                    .px(px(20.0))
                    .py(px(10.0))
                    .bg(th.base)
                    .border_b_1()
                    .border_color(th.hairline)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(track)
            });

        let body = if !app.lt.connected {
            render_not_connected_body(th, cx)
        } else {
            let mut inner = div().flex().flex_col().gap(px(14.0));
            if app.lt.store.is_rate_limited_now() {
                inner = inner.child(status_banner(
                    "Monthly API limit reached (1,000 requests/month UTC). Requests are paused until next month.",
                    th.red,
                    th.red_ink,
                    th.dark,
                ));
            }
            if let Some(link) = &existing_link
                && let Some(pid) = &link.pending_suggestion_id
                && link.journey_id.is_none()
            {
                inner = inner.child(status_banner(
                    &format!(
                        "This title was suggested to LastingTales and is pending admin approval (ID: {pid}). Once approved, search the catalogue to start a journey."
                    ),
                    th.green,
                    th.green_ink,
                    th.dark,
                ));
            }
            match m.tab {
                ModalTab::Overview => {
                    inner = inner.child(render_overview_tab(
                        app,
                        m,
                        existing_link.as_ref(),
                        th,
                        window,
                        cx,
                    ));
                }
                ModalTab::Finish => {
                    inner = inner.child(render_finish_tab(
                        app,
                        m,
                        existing_link.as_ref(),
                        th,
                        window,
                        cx,
                    ));
                }
                ModalTab::EditCounts => {
                    inner = inner.child(render_edit_counts_tab(
                        app,
                        m,
                        existing_link.as_ref(),
                        th,
                        window,
                        cx,
                    ));
                }
                ModalTab::Link => {
                    inner = inner.child(render_link_tab(app, m, th, window, cx));
                }
                ModalTab::Suggest => {
                    inner = inner.child(render_suggest_tab(app, m, th, window, cx));
                }
            }
            inner
        };

        div()
            .w(th.sz(700.0))
            .max_w_full()
            .h(th.sz(640.0))
            .max_h_full()
            .rounded(px(16.0))
            .bg(th.base)
            .border_1()
            .border_color(th.hairline)
            .shadow(th.popover_shadow())
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .when_some(tab_bar, |d, bar| d.child(bar))
            .child(
                div()
                    .id("lt-modal-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(20.0))
                    .child(body),
            )
    }

    fn render_not_connected_body(th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
        card(th)
            .p(px(28.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.0))
            .child(
                div()
                    .w(th.sz(56.0))
                    .h(th.sz(56.0))
                    .rounded(px(16.0))
                    .bg(with_alpha(th.mauve, if th.dark { 0.18 } else { 0.12 }))
                    .border_1()
                    .border_color(with_alpha(th.mauve, 0.35))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(lt_icon(30.0, th.mauve_ink)),
            )
            .child(
                div()
                    .text_size(th.sz(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.text)
                    .child("Connect your LastingTales account"),
            )
            .child(
                div()
                    .max_w(px(420.0))
                    .text_center()
                    .text_size(gpui::rems(13.0 / 16.0))
                    .text_color(th.subtext1)
                    .child("Sign in once via your browser to link books, update chapter counts, post reading progress with comments, and suggest missing titles."),
            )
            .child(
                button(
                    "lt-empty-open-settings",
                    "Open Settings → LastingTales",
                    Some(Icon::Gear),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_settings(SettingsPage::LastingTales, cx);
                })),
            )
    }

    fn render_overview_tab(
        app: &YeduApp,
        m: &BookModalState,
        link: Option<&BookLink>,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<YeduApp>,
    ) -> Div {
        let Some(link) = link else {
            return div();
        };
        let rate_limited = app.lt.store.is_rate_limited_now();
        let prog_val = link.last_posted_progress.unwrap_or(0);
        let frac = link
            .cached_total
            .filter(|&t| t > 0)
            .map(|t| (prog_val as f32 / t as f32).clamp(0.0, 1.0));
        let prog_text = match (link.last_posted_progress, link.cached_total) {
            (Some(p), Some(t)) => format!(
                "Chapter {} of {}",
                fmt_int(u64::from(p)),
                fmt_int(u64::from(t))
            ),
            (Some(p), None) => format!("Chapter {}", fmt_int(u64::from(p))),
            (None, Some(t)) => format!("0 of {} chapters", fmt_int(u64::from(t))),
            (None, None) => "No progress posted yet".to_owned(),
        };

        // Journey summary hero card
        let mut hero = card(th).p(px(16.0)).flex().flex_col().gap(px(10.0)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(th.sz(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .truncate()
                                .child(link.title.clone()),
                        )
                        .child(pill_badge(
                            link.media_type.label(),
                            th.blue,
                            th.blue_ink,
                            th.dark,
                        )),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.mauve_ink)
                        .child(prog_text),
                ),
        );
        if let Some(f) = frac {
            hero = hero.child(progress_bar(f, 6.0, th.mauve, th.lavender, th));
        }

        let mut col = div().flex().flex_col().gap(px(14.0)).child(hero);

        if link.journey_id.is_some() {
            // Post progress card
            let cur_num_str = app.lt.inputs.progress_num.read(cx).value.clone();
            let cur_num = cur_num_str.trim().parse::<u32>().unwrap_or(0);
            let comment_chars = app
                .lt
                .inputs
                .progress_comment
                .read(cx)
                .value
                .chars()
                .count();
            let over_limit = comment_chars > MAX_COMMENT_CHARS;

            let mut step_row = div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(step_btn(
                    "lt-step-m10",
                    "−10",
                    cur_num.saturating_sub(10),
                    th,
                    cx,
                ))
                .child(step_btn(
                    "lt-step-m1",
                    "−1",
                    cur_num.saturating_sub(1),
                    th,
                    cx,
                ))
                .child(div().w(px(110.0)).child(render_lt_input(
                    &app.lt.inputs.progress_num,
                    th,
                    window,
                    cx,
                )))
                .child(step_btn(
                    "lt-step-p1",
                    "+1",
                    cur_num.saturating_add(1).min(MAX_PROGRESS),
                    th,
                    cx,
                ))
                .child(step_btn(
                    "lt-step-p10",
                    "+10",
                    cur_num.saturating_add(10).min(MAX_PROGRESS),
                    th,
                    cx,
                ));

            if let Some(sp) = m.current_spine {
                let mapped = link.chapter_for_spine(sp);
                if mapped != cur_num {
                    step_row = step_row.child(
                        button(
                            "lt-use-current",
                            format!("Use current (Ch. {mapped})"),
                            None,
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(px(10.0))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            set_input(&this.lt.inputs.progress_num, mapped.to_string(), cx);
                            cx.notify();
                        })),
                    );
                }
            }

            let mut post_card = card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("POST PROGRESS", th.muted))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(th.subtext1)
                                .child("Chapter number"),
                        )
                        .child(step_row),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .text_color(th.subtext1)
                                        .child("Comment (optional)"),
                                )
                                .child(
                                    div()
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .text_color(if over_limit { th.red_ink } else { th.muted })
                                        .child(format!("{comment_chars} / {MAX_COMMENT_CHARS}")),
                                ),
                        )
                        .child(render_lt_input(
                            &app.lt.inputs.progress_comment,
                            th,
                            window,
                            cx,
                        )),
                )
                .child(
                    div()
                        .pt(px(2.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    button(
                                        "lt-post-progress-btn",
                                        if m.posting_progress {
                                            "Posting…"
                                        } else {
                                            "Post Progress"
                                        },
                                        Some(Icon::Check),
                                        ButtonVariant::Primary,
                                        m.posting_progress || rate_limited || over_limit,
                                        th,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.lt_submit_progress(cx);
                                        },
                                    )),
                                )
                                .child(
                                    button(
                                        "lt-overview-finish-btn",
                                        "Finish Journey…",
                                        Some(Icon::CheckCircle),
                                        ButtonVariant::Secondary,
                                        rate_limited,
                                        th,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.lt_switch_to_finish_tab(cx);
                                        },
                                    )),
                                ),
                        )
                        .child(if m.confirm_unlink {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    button(
                                        "lt-unlink-yes",
                                        "Confirm unlink",
                                        None,
                                        ButtonVariant::Danger,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(28.0))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            if let Some(m) = &mut this.lt.modal {
                                                let bid = m.book_id.clone();
                                                this.lt.store.remove_link(&bid);
                                                let _ = this.lt.store.save();
                                                m.tab = ModalTab::Link;
                                                m.confirm_unlink = false;
                                                m.progress_feedback = None;
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    button(
                                        "lt-unlink-no",
                                        "Cancel",
                                        None,
                                        ButtonVariant::Ghost,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(28.0))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            if let Some(m) = &mut this.lt.modal {
                                                m.confirm_unlink = false;
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                        } else {
                            div().child(
                                button(
                                    "lt-unlink-ask",
                                    "Unlink book",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(28.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if let Some(m) = &mut this.lt.modal {
                                            m.confirm_unlink = true;
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                );

            if let Some(fb) = &m.progress_feedback {
                match fb {
                    Ok(msg) => {
                        post_card =
                            post_card.child(status_banner(msg, th.green, th.green_ink, th.dark));
                    }
                    Err(msg) => {
                        if let Some(cap) = m.progress_cap_total {
                            post_card = post_card.child(cap_recovery_banner(
                                "lt-prog-cap",
                                msg,
                                cap,
                                false,
                                ModalTab::Overview,
                                th,
                                cx,
                            ));
                        } else {
                            post_card = post_card.child(status_banner(
                                msg,
                                th.yellow,
                                th.yellow_ink,
                                th.dark,
                            ));
                        }
                    }
                }
            }
            col = col.child(post_card);

            // Chapter offset calibration card (when reader position is known)
            if let Some(spine) = m.current_spine {
                let mapped = link.chapter_for_spine(spine);
                let bid_m = m.book_id.clone();
                let bid_p = m.book_id.clone();
                let bid_r = m.book_id.clone();
                let default_off = m.default_offset;
                let cal_card = card(th)
                    .p(px(14.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(kicker("CHAPTER NUMBERING", th.muted))
                            .child(
                                div()
                                    .text_size(gpui::rems(12.5 / 16.0))
                                    .text_color(th.text)
                                    .child(format!(
                                        "Reader section #{} maps to Chapter {}",
                                        spine + 1,
                                        mapped
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .text_color(th.muted)
                                    .child("Shift if the EPUB has front matter or extra sections before Chapter 1."),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                button("lt-cal-minus", "−", None, ButtonVariant::Secondary, mapped == 0, th)
                                    .w(th.sz(28.0))
                                    .h(th.sz(28.0))
                                    .px(px(0.0))
                                    .when(mapped > 0, |b| {
                                        b.on_click(cx.listener(move |this, _, _, cx| {
                                            let next = mapped.saturating_sub(1);
                                            if let Some(l) = this.lt.store.link_mut(&bid_m) {
                                                l.calibrate(spine, next);
                                                let _ = this.lt.store.save();
                                            }
                                            set_input(
                                                &this.lt.inputs.progress_num,
                                                next.to_string(),
                                                cx,
                                            );
                                            cx.notify();
                                        }))
                                    }),
                            )
                            .child(
                                button("lt-cal-plus", "+", None, ButtonVariant::Secondary, false, th)
                                    .w(th.sz(28.0))
                                    .h(th.sz(28.0))
                                    .px(px(0.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let next = mapped.saturating_add(1).min(MAX_PROGRESS);
                                        if let Some(l) = this.lt.store.link_mut(&bid_p) {
                                            l.calibrate(spine, next);
                                            let _ = this.lt.store.save();
                                        }
                                        set_input(&this.lt.inputs.progress_num, next.to_string(), cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                button("lt-cal-reset", "Reset", None, ButtonVariant::Ghost, false, th)
                                    .h(th.sz(28.0))
                                    .px(px(8.0))
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(l) = this.lt.store.link_mut(&bid_r) {
                                            l.chapter_offset = default_off;
                                            let next = l.chapter_for_spine(spine);
                                            let _ = this.lt.store.save();
                                            set_input(
                                                &this.lt.inputs.progress_num,
                                                next.to_string(),
                                                cx,
                                            );
                                        }
                                        cx.notify();
                                    })),
                            ),
                    );
                col = col.child(cal_card);
            }
        } else {
            // Closed journey recovery card
            let media_id = link.media_id.clone();
            let mut closed_card = card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(status_banner(
                    "The previous journey for this title is no longer open on LastingTales.",
                    th.yellow,
                    th.yellow_ink,
                    th.dark,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(!media_id.is_empty(), |d| {
                            let mid = media_id.clone();
                            d.child(
                                button(
                                    "lt-restart-journey",
                                    if m.starting_media_id.is_some() {
                                        "Starting…"
                                    } else {
                                        "Start New Journey"
                                    },
                                    Some(Icon::Play),
                                    ButtonVariant::Primary,
                                    m.starting_media_id.is_some() || rate_limited,
                                    th,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.lt_start_journey_for_modal(mid.clone(), cx);
                                    },
                                )),
                            )
                        })
                        .child(
                            button(
                                "lt-closed-search",
                                "Search Catalogue",
                                Some(Icon::MagnifyingGlass),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(m) = &mut this.lt.modal {
                                    m.tab = ModalTab::Link;
                                }
                                cx.notify();
                            })),
                        ),
                );
            if let Some(err) = &m.start_error {
                closed_card = closed_card.child(status_banner(err, th.red, th.red_ink, th.dark));
            }
            col = col.child(closed_card);
        }

        col
    }

    fn render_finish_tab(
        app: &YeduApp,
        m: &BookModalState,
        link: Option<&BookLink>,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<YeduApp>,
    ) -> Div {
        let rate_limited = app.lt.store.is_rate_limited_now();
        let is_standalone = m.standalone_journey.is_some();

        // Celebratory finished state after 201
        if let Some(done_msg) = &m.finish_done {
            let mut done_card = card(th)
                .p(px(26.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.0))
                .child(
                    div()
                        .w(th.sz(54.0))
                        .h(th.sz(54.0))
                        .rounded(px(16.0))
                        .bg(with_alpha(th.green, if th.dark { 0.20 } else { 0.14 }))
                        .border_1()
                        .border_color(with_alpha(th.green, 0.38))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::Confetti, 26.0, true, th.green_ink)),
                )
                .child(
                    div()
                        .text_size(th.sz(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child("Journey Finished!"),
                )
                .child(
                    div()
                        .max_w(px(460.0))
                        .text_center()
                        .text_size(gpui::rems(13.0 / 16.0))
                        .text_color(th.subtext1)
                        .child(done_msg.clone()),
                );

            if let Some(half) = m.finish_rating_half {
                done_card = done_card.child(pill_badge(
                    format!("★ {} / 5", format_half_stars(half)),
                    th.yellow,
                    th.yellow_ink,
                    th.dark,
                ));
            }

            let mut actions = div().pt(px(4.0)).flex().items_center().gap(px(8.0));
            if !is_standalone {
                actions = actions.child(
                    button(
                        "lt-finish-done-overview",
                        "Back to Journey",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(m) = &mut this.lt.modal {
                            m.tab = ModalTab::Overview;
                            m.finish_done = None;
                        }
                        cx.notify();
                    })),
                );
            }
            actions = actions.child(
                button(
                    "lt-finish-done-close",
                    "Done",
                    Some(Icon::Check),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.active_modal = None;
                    cx.notify();
                })),
            );
            return done_card.child(actions);
        }

        let (title, media_type, current_prog, current_total) =
            if let Some(sj) = &m.standalone_journey {
                (sj.title.clone(), sj.media_type, sj.progress, sj.total)
            } else if let Some(l) = link {
                (
                    l.title.clone(),
                    l.media_type,
                    l.last_posted_progress,
                    l.cached_total,
                )
            } else {
                return div();
            };

        let prog_str = app.lt.inputs.finish_progress.read(cx).value.clone();
        let prog_trimmed = prog_str.trim();
        let using_server_default =
            prog_trimmed.is_empty() || prog_trimmed == m.finish_initial_progress.trim();
        let cur_num = prog_trimmed.parse::<u32>().unwrap_or(0);

        let comment_chars = app.lt.inputs.finish_comment.read(cx).value.chars().count();
        let review_chars = app.lt.inputs.finish_review.read(cx).value.chars().count();
        let comment_over = comment_chars > MAX_COMMENT_CHARS;
        let review_over = review_chars > MAX_REVIEW_CHARS;

        let summary_text = match (current_prog, current_total) {
            (Some(p), Some(t)) => {
                format!("Ch. {} / {}", fmt_int(u64::from(p)), fmt_int(u64::from(t)))
            }
            (Some(p), None) => format!("Ch. {}", fmt_int(u64::from(p))),
            (None, Some(t)) => format!("0 / {}", fmt_int(u64::from(t))),
            (None, None) => "No progress yet".to_owned(),
        };

        // Compact journey context header
        let header_card = card(th)
            .p(px(14.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .child(
                        div()
                            .text_size(th.sz(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.text)
                            .truncate()
                            .child(title),
                    )
                    .child(pill_badge(
                        media_type.label(),
                        th.blue,
                        th.blue_ink,
                        th.dark,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.subtext1)
                            .child(summary_text),
                    )
                    .child(pill_badge("Date: Today", th.teal, th.teal_ink, th.dark)),
            );

        // Final chapter stepper + server-default indicator
        let mut chapter_row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(finish_step_btn(
                "lt-fin-m10",
                "−10",
                cur_num.saturating_sub(10),
                th,
                cx,
            ))
            .child(finish_step_btn(
                "lt-fin-m1",
                "−1",
                cur_num.saturating_sub(1),
                th,
                cx,
            ))
            .child(div().w(px(118.0)).child(render_lt_input(
                &app.lt.inputs.finish_progress,
                th,
                window,
                cx,
            )))
            .child(finish_step_btn(
                "lt-fin-p1",
                "+1",
                cur_num.saturating_add(1).min(MAX_PROGRESS),
                th,
                cx,
            ))
            .child(finish_step_btn(
                "lt-fin-p10",
                "+10",
                cur_num.saturating_add(10).min(MAX_PROGRESS),
                th,
                cx,
            ));

        if using_server_default {
            chapter_row = chapter_row.child(pill_badge(
                "Server default · never backwards",
                th.green,
                th.green_ink,
                th.dark,
            ));
        } else {
            let initial = m.finish_initial_progress.clone();
            chapter_row = chapter_row.child(
                button(
                    "lt-fin-reset-default",
                    "Use server default",
                    None,
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .text_size(gpui::rems(11.5 / 16.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    set_input(&this.lt.inputs.finish_progress, initial.clone(), cx);
                    if let Some(m) = &mut this.lt.modal {
                        m.finish_cap_total = None;
                    }
                    cx.notify();
                })),
            );
        }

        // Half-star rating selector (0.5 .. 5.0 in 0.5 steps)
        let mut rating_track = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .p(px(4.0))
            .rounded(px(9.0))
            .bg(th.mantle)
            .border_1()
            .border_color(th.hairline);

        for half in 1u8..=10 {
            let is_filled = m.finish_rating_half.is_some_and(|sel| half <= sel);
            let is_exact = m.finish_rating_half == Some(half);
            let label = format_half_stars(half);
            let hover_bg = with_alpha(th.yellow, if th.dark { 0.30 } else { 0.24 });
            let bg = if is_exact {
                with_alpha(th.yellow, if th.dark { 0.34 } else { 0.26 })
            } else if is_filled {
                with_alpha(th.yellow, if th.dark { 0.18 } else { 0.14 })
            } else {
                th.base
            };
            let border = if is_exact {
                with_alpha(th.yellow, 0.70)
            } else if is_filled {
                with_alpha(th.yellow, 0.38)
            } else {
                th.hairline
            };
            let fg = if is_filled { th.yellow_ink } else { th.muted };
            rating_track = rating_track.child(
                div()
                    .id(("lt-rating-step", usize::from(half)))
                    .flex_1()
                    .h(th.sz(28.0))
                    .rounded(px(6.0))
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .cursor(CursorStyle::PointingHand)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(gpui::rems(11.5 / 16.0))
                    .font_weight(if is_exact {
                        FontWeight::BOLD
                    } else if is_filled {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(fg)
                    .hover(move |s| s.bg(hover_bg).text_color(th.yellow_ink))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(m) = &mut this.lt.modal {
                            m.finish_rating_half = if m.finish_rating_half == Some(half) {
                                None
                            } else {
                                Some(half)
                            };
                        }
                        cx.notify();
                    }))
                    .child(label),
            );
        }

        let rating_header_right = if let Some(half) = m.finish_rating_half {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(999.0))
                        .bg(with_alpha(th.yellow, if th.dark { 0.22 } else { 0.16 }))
                        .child(icon(Icon::Star, 12.0, true, th.yellow_ink))
                        .child(
                            div()
                                .text_size(gpui::rems(11.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.yellow_ink)
                                .child(format!("{} / 5", format_half_stars(half))),
                        ),
                )
                .child(
                    button(
                        "lt-rating-clear",
                        "Clear",
                        None,
                        ButtonVariant::Ghost,
                        false,
                        th,
                    )
                    .h(th.sz(22.0))
                    .px(px(7.0))
                    .text_size(gpui::rems(11.0 / 16.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(m) = &mut this.lt.modal {
                            m.finish_rating_half = None;
                        }
                        cx.notify();
                    })),
                )
        } else {
            div()
                .text_size(gpui::rems(11.5 / 16.0))
                .text_color(th.muted)
                .child("Optional · click a star step")
        };

        let mut form_card = card(th)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(kicker("FINISH JOURNEY", th.muted))
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.muted)
                            .child("All fields are optional. Saved all-or-nothing under today's date in your time zone."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.subtext1)
                            .child("Final chapter (optional)"),
                    )
                    .child(chapter_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.subtext1)
                                    .child("Rating (0.5 – 5 stars)"),
                            )
                            .child(rating_header_right),
                    )
                    .child(rating_track),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.subtext1)
                                    .child("Finished note (optional)"),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(if comment_over { th.red_ink } else { th.muted })
                                    .child(format!("{comment_chars} / {MAX_COMMENT_CHARS}")),
                            ),
                    )
                    .child(render_lt_input(
                        &app.lt.inputs.finish_comment,
                        th,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.subtext1)
                                    .child("Review (optional)"),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(if review_over { th.red_ink } else { th.muted })
                                    .child(format!("{review_chars} / {MAX_REVIEW_CHARS}")),
                            ),
                    )
                    .child(render_lt_input(
                        &app.lt.inputs.finish_review,
                        th,
                        window,
                        cx,
                    )),
            );

        if let Some(err) = &m.finish_error {
            if let Some(cap) = m.finish_cap_total {
                form_card = form_card.child(cap_recovery_banner(
                    "lt-fin-cap",
                    err,
                    cap,
                    true,
                    ModalTab::Finish,
                    th,
                    cx,
                ));
            } else {
                form_card = form_card.child(status_banner(err, th.yellow, th.yellow_ink, th.dark));
            }
        }

        let journey_still_open = if let Some(sj) = &m.standalone_journey {
            app.lt
                .store
                .journeys
                .iter()
                .any(|j| j.journey_id == sj.journey_id)
        } else {
            link.is_some_and(|l| l.journey_id.is_some())
        };

        let mut footer_btns = div().pt(px(2.0)).flex().items_center().gap(px(8.0)).child(
            button(
                "lt-submit-finish-btn",
                if m.finish_busy {
                    "Finishing…"
                } else {
                    "Finish Journey"
                },
                Some(Icon::CheckCircle),
                ButtonVariant::Primary,
                !journey_still_open || m.finish_busy || rate_limited || comment_over || review_over,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.lt_submit_finish(cx);
            })),
        );

        if is_standalone {
            footer_btns = footer_btns.child(
                button(
                    "lt-finish-cancel",
                    "Cancel",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.active_modal = None;
                    cx.notify();
                })),
            );
        } else {
            footer_btns = footer_btns.child(
                button(
                    "lt-finish-back",
                    "Back",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(m) = &mut this.lt.modal {
                        m.tab = ModalTab::Overview;
                    }
                    cx.notify();
                })),
            );
        }

        form_card = form_card.child(footer_btns);

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(header_card)
            .child(form_card)
    }

    fn render_edit_counts_tab(
        app: &YeduApp,
        m: &BookModalState,
        link: Option<&BookLink>,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<YeduApp>,
    ) -> Div {
        let Some(title) = link
            .map(|l| l.title.clone())
            .or_else(|| m.standalone_journey.as_ref().map(|j| j.title.clone()))
        else {
            return div();
        };
        let rate_limited = app.lt.store.is_rate_limited_now();
        let has_detected = m.metadata.character_count.is_some()
            || m.metadata.chapter_count.is_some()
            || m.metadata.extra_chapter_count.is_some();

        let mut edit_card = card(th)
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(kicker("EDITION COUNTS", th.muted))
                            .child(
                                div()
                                    .text_size(gpui::rems(13.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .text_color(th.muted)
                                    .child("Leave any field blank to clear your override and use the catalogue default."),
                            ),
                    )
                    .when(has_detected, |d| {
                        d.child(
                            button(
                                "lt-fill-analysis",
                                "Fill from book analysis",
                                Some(Icon::Lightbulb),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(px(10.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let meta = this.lt.modal.as_ref().map(|m| m.metadata.clone());
                                if let Some(meta) = meta {
                                    if let Some(c) = meta.character_count {
                                        set_input(&this.lt.inputs.edit_chars, c.to_string(), cx);
                                    }
                                    if let Some(ch) = meta.chapter_count {
                                        set_input(&this.lt.inputs.edit_main, ch.to_string(), cx);
                                    }
                                    if let Some(ex) = meta.extra_chapter_count {
                                        set_input(&this.lt.inputs.edit_extra, ex.to_string(), cx);
                                    }
                                }
                                cx.notify();
                            })),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(field_box(
                        "Character count",
                        render_lt_input(&app.lt.inputs.edit_chars, th, window, cx),
                        th,
                    ))
                    .child(field_box(
                        "Main chapters",
                        render_lt_input(&app.lt.inputs.edit_main, th, window, cx),
                        th,
                    ))
                    .child(field_box(
                        "Extra chapters",
                        render_lt_input(&app.lt.inputs.edit_extra, th, window, cx),
                        th,
                    )),
            );

        if let Some(err) = &m.edit_error {
            let full_msg = match m.edit_conflict_progress {
                Some(p) => format!("{err} (Current LastingTales progress: chapter {p}.)"),
                None => err.clone(),
            };
            edit_card =
                edit_card.child(status_banner(&full_msg, th.yellow, th.yellow_ink, th.dark));
        }

        edit_card = edit_card.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    button(
                        "lt-save-counts",
                        if m.edit_busy {
                            "Saving…"
                        } else {
                            "Save Counts"
                        },
                        Some(Icon::FloppyDisk),
                        ButtonVariant::Primary,
                        m.edit_busy || rate_limited,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lt_submit_patch(cx);
                    })),
                )
                .child(
                    button(
                        "lt-edit-back",
                        "Back",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(m) = &mut this.lt.modal {
                            m.tab = m.edit_return_tab;
                        }
                        cx.notify();
                    })),
                ),
        );

        edit_card
    }

    fn render_link_tab(
        app: &YeduApp,
        m: &BookModalState,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<YeduApp>,
    ) -> Div {
        let rate_limited = app.lt.store.is_rate_limited_now();
        let mut col = div().flex().flex_col().gap(px(14.0));

        // 1. Existing open journeys quick-attach card
        let mut open_card = card(th).p(px(14.0)).flex().flex_col().gap(px(8.0)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(kicker("YOUR OPEN JOURNEYS", th.muted))
                .child(
                    button(
                        "lt-link-refresh-j",
                        if app.lt.busy_journeys {
                            "Refreshing…"
                        } else {
                            "Refresh"
                        },
                        Some(Icon::ArrowClockwise),
                        ButtonVariant::Ghost,
                        app.lt.busy_journeys || rate_limited,
                        th,
                    )
                    .h(th.sz(24.0))
                    .px(px(8.0))
                    .text_size(gpui::rems(11.0 / 16.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lt_refresh_journeys(cx);
                    })),
                ),
        );

        if app.lt.store.journeys.is_empty() {
            open_card = open_card.child(
                div()
                    .text_size(gpui::rems(12.0 / 16.0))
                    .text_color(th.muted)
                    .child("No open journeys listed. Search the catalogue below to start one."),
            );
        } else {
            for (ji, j) in app.lt.store.journeys.iter().enumerate() {
                let bid = m.book_id.clone();
                let j_clone = j.clone();
                let off = m.default_offset;
                open_card = open_card.child(
                    div()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .bg(th.mantle)
                        .border_1()
                        .border_color(th.hairline)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(gpui::rems(13.0 / 16.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(th.text)
                                        .truncate()
                                        .child(j.title.clone()),
                                )
                                .child(pill_badge(
                                    j.media_type.label(),
                                    th.blue,
                                    th.blue_ink,
                                    th.dark,
                                ))
                                .child(
                                    div()
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(th.muted)
                                        .child(format!(
                                            "Ch. {}{}",
                                            j.progress.unwrap_or(0),
                                            j.total.map_or_else(String::new, |t| format!("/{t}"))
                                        )),
                                ),
                        )
                        .child(
                            button(
                                ("lt-attach-open", ji),
                                "Link",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(12.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.lt_attach_existing_journey(
                                        bid.clone(),
                                        j_clone.clone(),
                                        off,
                                        cx,
                                    );
                                },
                            )),
                        ),
                );
            }
        }
        col = col.child(open_card);

        // 2. Catalogue search card
        let mut search_card = card(th)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(kicker("SEARCH CATALOGUE", th.muted))
            .child(
                div()
                    .flex()
                    .gap(px(10.0))
                    .child(field_box(
                        "Title",
                        render_lt_input(&app.lt.inputs.search_title, th, window, cx),
                        th,
                    ))
                    .child(field_box(
                        "Author",
                        render_lt_input(&app.lt.inputs.search_author, th, window, cx),
                        th,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        button(
                            "lt-search-go",
                            if m.search_busy {
                                "Searching…"
                            } else {
                                "Search"
                            },
                            Some(Icon::MagnifyingGlass),
                            ButtonVariant::Primary,
                            m.search_busy || rate_limited,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.lt_trigger_search(1, cx);
                        })),
                    )
                    .child(
                        button(
                            "lt-goto-suggest",
                            "Title not listed? Suggest it…",
                            None,
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(m) = &mut this.lt.modal {
                                m.tab = ModalTab::Suggest;
                                m.suggest_done = None;
                                m.suggest_error = None;
                            }
                            cx.notify();
                        })),
                    ),
            );

        if let Some(err) = &m.search_error {
            search_card = search_card.child(status_banner(err, th.yellow, th.yellow_ink, th.dark));
        }
        if let Some(err) = &m.start_error {
            search_card = search_card.child(status_banner(err, th.red, th.red_ink, th.dark));
        }

        if let Some(sr) = &m.search_result {
            let total_pages = sr.total_results.div_ceil(10).max(1);
            let cur_page = sr.page;
            search_card = search_card.child(
                div()
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(th.hairline)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.muted)
                            .child(format!(
                                "{} result{} · Page {} of {}",
                                sr.total_results,
                                if sr.total_results == 1 { "" } else { "s" },
                                cur_page,
                                total_pages
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(cur_page > 1, |d| {
                                d.child(
                                    button(
                                        "lt-page-prev",
                                        "Prev",
                                        Some(Icon::CaretLeft),
                                        ButtonVariant::Secondary,
                                        m.search_busy,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.lt_trigger_search(cur_page.saturating_sub(1), cx);
                                        },
                                    )),
                                )
                            })
                            .when(cur_page < total_pages, |d| {
                                d.child(
                                    button(
                                        "lt-page-next",
                                        "Next",
                                        Some(Icon::CaretRight),
                                        ButtonVariant::Secondary,
                                        m.search_busy,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.lt_trigger_search(cur_page + 1, cx);
                                        },
                                    )),
                                )
                            }),
                    ),
            );

            if sr.results.is_empty() {
                search_card = search_card.child(
                    div()
                        .p(px(14.0))
                        .rounded(px(10.0))
                        .bg(th.mantle)
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.muted)
                        .child("No matching books or web novels found. Try another query or suggest the title to LastingTales."),
                );
            } else {
                for (ri, r) in sr.results.iter().enumerate() {
                    let already_open = app
                        .lt
                        .store
                        .journeys
                        .iter()
                        .find(|j| j.media_id == r.media_id)
                        .cloned();
                    let starting_this = m.starting_media_id.as_deref() == Some(r.media_id.as_str());
                    let cover_el = match m.thumbs.get(&r.media_id) {
                        Some(Some(rimg)) => div()
                            .w(px(46.0))
                            .h(px(64.0))
                            .flex_none()
                            .rounded(px(6.0))
                            .overflow_hidden()
                            .border_1()
                            .border_color(th.hairline)
                            .child(
                                img(rimg.clone())
                                    .w(px(46.0))
                                    .h(px(64.0))
                                    .object_fit(ObjectFit::Cover),
                            ),
                        _ => div()
                            .w(px(46.0))
                            .h(px(64.0))
                            .flex_none()
                            .rounded(px(6.0))
                            .bg(th.surface0)
                            .border_1()
                            .border_color(th.hairline)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(Icon::BookOpen, 18.0, false, th.muted)),
                    };

                    let mut meta_bits = Vec::new();
                    if let Some(c) = r.character_count {
                        meta_bits.push(format!("{} chars", fmt_int(u64::from(c))));
                    }
                    if let Some(mc) = r.main_chapter_count {
                        meta_bits.push(format!("{mc} ch"));
                    }
                    if let Some(ec) = r.extra_chapter_count
                        && ec > 0
                    {
                        meta_bits.push(format!("+{ec} extra"));
                    }

                    let bid = m.book_id.clone();
                    let off = m.default_offset;
                    let mid = r.media_id.clone();

                    let action_btn = if let Some(j) = already_open {
                        button(
                            ("lt-res-link", ri),
                            "Link Open Journey",
                            None,
                            ButtonVariant::Secondary,
                            m.starting_media_id.is_some(),
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(px(12.0))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.lt_attach_existing_journey(bid.clone(), j.clone(), off, cx);
                        }))
                    } else {
                        button(
                            ("lt-res-start", ri),
                            if starting_this {
                                "Starting…"
                            } else {
                                "Start Journey"
                            },
                            None,
                            ButtonVariant::Primary,
                            m.starting_media_id.is_some() || rate_limited,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(px(12.0))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.lt_start_journey_for_modal(mid.clone(), cx);
                        }))
                    };

                    search_card = search_card.child(
                        div()
                            .p(px(10.0))
                            .rounded(px(10.0))
                            .bg(th.mantle)
                            .border_1()
                            .border_color(th.hairline)
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(cover_el)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(7.0))
                                            .child(
                                                div()
                                                    .text_size(gpui::rems(13.5 / 16.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(th.text)
                                                    .truncate()
                                                    .child(r.title.clone()),
                                            )
                                            .child(pill_badge(
                                                r.media_type.label(),
                                                th.blue,
                                                th.blue_ink,
                                                th.dark,
                                            )),
                                    )
                                    .when_some(r.author.clone(), |d, a| {
                                        d.child(
                                            div()
                                                .text_size(gpui::rems(12.0 / 16.0))
                                                .text_color(th.subtext1)
                                                .truncate()
                                                .child(a),
                                        )
                                    })
                                    .when(!meta_bits.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_size(gpui::rems(11.5 / 16.0))
                                                .text_color(th.muted)
                                                .child(meta_bits.join(" · ")),
                                        )
                                    }),
                            )
                            .child(action_btn),
                    );
                }
            }
        }

        col.child(search_card)
    }

    fn render_suggest_tab(
        app: &YeduApp,
        m: &BookModalState,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<YeduApp>,
    ) -> Div {
        let rate_limited = app.lt.store.is_rate_limited_now();
        if let Some(done) = &m.suggest_done {
            let mut done_card =
                card(th)
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(status_banner(
                        &format!(
                            "Suggestion submitted (status: {}). Pending title ID: {}",
                            done.status, done.id
                        ),
                        th.green,
                        th.green_ink,
                        th.dark,
                    ));
            match (done.image_added, &done.image_error) {
                (Some(true), _) => {
                    done_card = done_card.child(
                        div()
                            .text_size(gpui::rems(12.5 / 16.0))
                            .text_color(th.subtext1)
                            .child("Cover image attached successfully."),
                    );
                }
                (Some(false), err) => {
                    done_card = done_card.child(status_banner(
                        &format!(
                            "Title was saved, but the cover image could not be attached ({}).",
                            err.as_deref().unwrap_or("upload_failed")
                        ),
                        th.yellow,
                        th.yellow_ink,
                        th.dark,
                    ));
                }
                _ => {}
            }
            return done_card.child(
                div().child(
                    button(
                        "lt-sug-done-back",
                        "Back to Search",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(m) = &mut this.lt.modal {
                            m.tab = ModalTab::Link;
                        }
                        cx.notify();
                    })),
                ),
            );
        }

        // Language chips
        let mut lang_row = div().flex().flex_wrap().gap(px(6.0));
        for (li, &(code, label)) in SUGGESTION_LANGUAGES.iter().enumerate() {
            let active = m.suggest_language == code;
            let code_s = code.to_owned();
            lang_row = lang_row.child(choice_chip(("lt-lang", li), label, active, th).on_click(
                cx.listener(move |this, _, _, cx| {
                    if let Some(m) = &mut this.lt.modal {
                        m.suggest_language = code_s.clone();
                    }
                    cx.notify();
                }),
            ));
        }

        // Region chips
        let mut reg_row = div().flex().flex_wrap().gap(px(6.0));
        for (ri, &(code, label)) in SUGGESTION_REGIONS.iter().enumerate() {
            let active = m.suggest_region == code;
            let code_s = code.to_owned();
            let short = if code.is_empty() { "None" } else { code };
            reg_row = reg_row.child(
                choice_chip(("lt-reg", ri), short, active, th)
                    .tooltip(tip(label, th.dark))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(m) = &mut this.lt.modal {
                            m.suggest_region = code_s.clone();
                        }
                        cx.notify();
                    })),
            );
        }

        // Cover sub-card
        let cover_row = div()
            .p(px(12.0))
            .rounded(px(10.0))
            .bg(th.mantle)
            .border_1()
            .border_color(th.hairline)
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(match &m.cover_preview {
                Some(rimg) => div()
                    .w(px(48.0))
                    .h(px(66.0))
                    .flex_none()
                    .rounded(px(6.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(th.hairline)
                    .child(
                        img(rimg.clone())
                            .w(px(48.0))
                            .h(px(66.0))
                            .object_fit(ObjectFit::Cover),
                    ),
                None => div()
                    .w(px(48.0))
                    .h(px(66.0))
                    .flex_none()
                    .rounded(px(6.0))
                    .bg(th.surface0)
                    .border_1()
                    .border_color(th.hairline)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::Image, 18.0, false, th.muted)),
            })
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(13.0 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.text)
                                    .child("Cover image (optional)"),
                            )
                            .when(m.prepared_cover.is_some(), |d| {
                                d.child(
                                    toggle_switch("lt-sug-cover-on", m.suggest_include_cover, th)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(m) = &mut this.lt.modal {
                                                m.suggest_include_cover = !m.suggest_include_cover;
                                            }
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(th.muted)
                            .child(if let Some(cov) = &m.prepared_cover {
                                format!(
                                    "JPEG {}×{} px · {:.1} KB / {:.0} KB max",
                                    cov.width,
                                    cov.height,
                                    cov.bytes.len() as f64 / 1024.0,
                                    MAX_COVER_BYTES as f64 / 1024.0
                                )
                            } else if m.preparing {
                                "Checking EPUB cover…".to_owned()
                            } else {
                                "No EPUB cover found. You can pick a JPEG/WebP/PNG file.".to_owned()
                            }),
                    )
                    .when_some(m.cover_error.clone(), |d, e| {
                        d.child(
                            div()
                                .text_size(gpui::rems(11.5 / 16.0))
                                .text_color(th.yellow_ink)
                                .child(e),
                        )
                    }),
            )
            .child(
                button(
                    "lt-pick-cover",
                    "Choose…",
                    Some(Icon::Image),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .text_size(gpui::rems(11.5 / 16.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.lt_pick_cover_file(cx);
                })),
            );

        let mut sug_card = card(th)
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(kicker("SUGGEST MISSING TITLE", th.muted))
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.muted)
                            .child("Submitted titles wait for admin approval before they appear in search (up to 10 pending)."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(gpui::rems(12.5 / 16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.subtext1)
                            .child("Media type *"),
                    )
                    .child(
                        segmented_track(th)
                            .child(
                                segmented_item(
                                    "lt-type-wn",
                                    "Web novel",
                                    m.suggest_type == MediaType::WebNovel,
                                    th,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(m) = &mut this.lt.modal {
                                        m.suggest_type = MediaType::WebNovel;
                                    }
                                    cx.notify();
                                })),
                            )
                            .child(
                                segmented_item(
                                    "lt-type-book",
                                    "Book",
                                    m.suggest_type == MediaType::Book,
                                    th,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(m) = &mut this.lt.modal {
                                        m.suggest_type = MediaType::Book;
                                    }
                                    cx.notify();
                                })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(10.0))
                    .child(field_box(
                        "Title *",
                        render_lt_input(&app.lt.inputs.suggest_name, th, window, cx),
                        th,
                    ))
                    .child(field_box(
                        "Author",
                        render_lt_input(&app.lt.inputs.suggest_author, th, window, cx),
                        th,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.subtext1)
                            .child("Written language *"),
                    )
                    .child(lang_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.subtext1)
                            .child("Region (optional)"),
                    )
                    .child(reg_row),
            )
            .child(
                div()
                    .flex()
                    .gap(px(10.0))
                    .child(field_box(
                        "Character count",
                        render_lt_input(&app.lt.inputs.suggest_chars, th, window, cx),
                        th,
                    ))
                    .child(field_box(
                        "Main chapters",
                        render_lt_input(&app.lt.inputs.suggest_main, th, window, cx),
                        th,
                    ))
                    .child(field_box(
                        "Extra chapters",
                        render_lt_input(&app.lt.inputs.suggest_extra, th, window, cx),
                        th,
                    )),
            )
            .child(cover_row);

        if let Some(err) = &m.suggest_error {
            sug_card = sug_card.child(status_banner(err, th.yellow, th.yellow_ink, th.dark));
        }

        sug_card.child(
            div()
                .pt(px(2.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    button(
                        "lt-submit-suggestion",
                        if m.suggest_busy {
                            "Submitting…"
                        } else {
                            "Submit Suggestion"
                        },
                        Some(Icon::Check),
                        ButtonVariant::Primary,
                        m.suggest_busy || rate_limited,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lt_submit_suggestion(cx);
                    })),
                )
                .child(
                    button(
                        "lt-sug-back",
                        "Back",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(m) = &mut this.lt.modal {
                            m.tab = ModalTab::Link;
                        }
                        cx.notify();
                    })),
                ),
        )
    }

    fn field_box(label: &'static str, input: AnyElement, th: &YeduTheme) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(gpui::rems(12.0 / 16.0))
                    .text_color(th.subtext1)
                    .child(label),
            )
            .child(input)
    }

    fn step_btn(
        id: &'static str,
        label: &'static str,
        target: u32,
        th: &YeduTheme,
        cx: &mut Context<YeduApp>,
    ) -> gpui::Stateful<Div> {
        button(id, label, None, ButtonVariant::Secondary, false, th)
            .h(th.sz(30.0))
            .px(px(10.0))
            .text_size(gpui::rems(12.0 / 16.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                set_input(&this.lt.inputs.progress_num, target.to_string(), cx);
                cx.notify();
            }))
    }

    fn choice_chip(
        id: impl Into<gpui::ElementId>,
        label: impl Into<SharedString>,
        active: bool,
        th: &YeduTheme,
    ) -> gpui::Stateful<Div> {
        let hover_bg = if active {
            with_alpha(th.mauve, if th.dark { 0.28 } else { 0.20 })
        } else {
            th.hover_fill
        };
        let hover_fg = if active { th.mauve_ink } else { th.text };
        div()
            .id(id)
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(7.0))
            .bg(if active {
                with_alpha(th.mauve, if th.dark { 0.22 } else { 0.14 })
            } else {
                th.mantle
            })
            .border_1()
            .border_color(if active {
                with_alpha(th.mauve, 0.55)
            } else {
                th.hairline
            })
            .cursor(CursorStyle::PointingHand)
            .text_size(gpui::rems(12.0 / 16.0))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .text_color(if active { th.mauve_ink } else { th.subtext1 })
            .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
            .child(label.into())
    }

    fn finish_prefill_for_journey(j: &Journey) -> String {
        let count = j.main_chapter_count.or(j.total);
        match (j.progress, count) {
            (Some(p), Some(t)) => p.max(t).to_string(),
            (Some(p), None) => p.to_string(),
            (None, Some(t)) => t.to_string(),
            (None, None) => String::new(),
        }
    }

    fn finish_prefill_for_link(link: Option<&BookLink>, journeys: &[Journey]) -> String {
        let Some(link) = link else {
            return String::new();
        };
        let live_journey = link
            .journey_id
            .as_deref()
            .and_then(|jid| journeys.iter().find(|j| j.journey_id == jid));
        let prog = live_journey
            .and_then(|j| j.progress)
            .or(link.last_posted_progress);
        let count = live_journey
            .and_then(|j| j.main_chapter_count)
            .or(link.main_chapter_count)
            .or_else(|| live_journey.and_then(|j| j.total))
            .or(link.cached_total);
        match (prog, count) {
            (Some(p), Some(c)) => p.max(c).to_string(),
            (Some(p), None) => p.to_string(),
            (None, Some(c)) => c.to_string(),
            (None, None) => String::new(),
        }
    }

    fn format_half_stars(half_stars: u8) -> String {
        if half_stars.is_multiple_of(2) {
            format!("{}", half_stars / 2)
        } else {
            format!("{}.5", half_stars / 2)
        }
    }

    fn finish_step_btn(
        id: &'static str,
        label: &'static str,
        target: u32,
        th: &YeduTheme,
        cx: &mut Context<YeduApp>,
    ) -> gpui::Stateful<Div> {
        button(id, label, None, ButtonVariant::Secondary, false, th)
            .h(th.sz(30.0))
            .px(px(10.0))
            .text_size(gpui::rems(12.0 / 16.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                set_input(&this.lt.inputs.finish_progress, target.to_string(), cx);
                if let Some(m) = &mut this.lt.modal {
                    m.finish_cap_total = None;
                }
                cx.notify();
            }))
    }

    fn cap_recovery_banner(
        id_prefix: &'static str,
        msg: &str,
        cap_total: u32,
        for_finish: bool,
        return_tab: ModalTab,
        th: &YeduTheme,
        cx: &mut Context<YeduApp>,
    ) -> Div {
        let mut actions = div().flex().items_center().flex_wrap().gap(px(8.0)).child(
            button(
                (id_prefix, 1usize),
                format!("Set to Ch. {cap_total}"),
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .h(th.sz(26.0))
            .px(px(10.0))
            .text_size(gpui::rems(11.5 / 16.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                if for_finish {
                    set_input(&this.lt.inputs.finish_progress, cap_total.to_string(), cx);
                    if let Some(m) = &mut this.lt.modal {
                        m.finish_error = None;
                        m.finish_cap_total = None;
                    }
                } else {
                    set_input(&this.lt.inputs.progress_num, cap_total.to_string(), cx);
                    if let Some(m) = &mut this.lt.modal {
                        m.progress_feedback = None;
                        m.progress_cap_total = None;
                    }
                }
                cx.notify();
            })),
        );

        if for_finish {
            actions = actions.child(
                button(
                    (id_prefix, 2usize),
                    "Use server default",
                    None,
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .h(th.sz(26.0))
                .px(px(10.0))
                .text_size(gpui::rems(11.5 / 16.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    let initial = this
                        .lt
                        .modal
                        .as_ref()
                        .map(|m| m.finish_initial_progress.clone())
                        .unwrap_or_default();
                    set_input(&this.lt.inputs.finish_progress, initial, cx);
                    if let Some(m) = &mut this.lt.modal {
                        m.finish_error = None;
                        m.finish_cap_total = None;
                    }
                    cx.notify();
                })),
            );
        }

        actions = actions.child(
            button(
                (id_prefix, 3usize),
                "Edit chapter counts…",
                Some(Icon::Pencil),
                ButtonVariant::Secondary,
                false,
                th,
            )
            .h(th.sz(26.0))
            .px(px(10.0))
            .text_size(gpui::rems(11.5 / 16.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.lt_switch_to_edit_counts_tab(return_tab, cx);
            })),
        );

        div()
            .px(px(12.0))
            .py(px(10.0))
            .rounded(px(9.0))
            .bg(with_alpha(th.yellow, if th.dark { 0.14 } else { 0.10 }))
            .border_1()
            .border_color(with_alpha(th.yellow, if th.dark { 0.36 } else { 0.28 }))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(gpui::rems(12.0 / 16.0))
                    .text_color(th.yellow_ink)
                    .child(msg.to_owned()),
            )
            .child(actions)
    }

    fn status_banner(msg: &str, tint: Hsla, ink: Hsla, dark: bool) -> Div {
        div()
            .px(px(12.0))
            .py(px(9.0))
            .rounded(px(9.0))
            .bg(with_alpha(tint, if dark { 0.14 } else { 0.10 }))
            .border_1()
            .border_color(with_alpha(tint, if dark { 0.36 } else { 0.28 }))
            .text_size(gpui::rems(12.0 / 16.0))
            .text_color(ink)
            .child(msg.to_owned())
    }

    /// Reusable LastingTales button with bespoke icon for Book Overview / toolbars.
    pub fn lt_action_button(
        id: impl Into<gpui::ElementId>,
        summary: Option<String>,
        active: bool,
        th: &YeduTheme,
    ) -> gpui::Stateful<Div> {
        let fg = if active { th.mauve_ink } else { th.text };
        let bg = if active {
            with_alpha(th.mauve, if th.dark { 0.18 } else { 0.12 })
        } else {
            th.surface0
        };
        let bg_hover = if active {
            with_alpha(th.mauve, if th.dark { 0.25 } else { 0.18 })
        } else {
            th.surface1
        };
        let border = if active {
            with_alpha(th.mauve, if th.dark { 0.42 } else { 0.34 })
        } else {
            with_alpha(th.surface1, if th.dark { 0.9 } else { 0.8 })
        };
        let label = match summary {
            Some(s) => format!("LastingTales · {s}"),
            None => "LastingTales".to_owned(),
        };
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(th.sz(7.0))
            .h(th.sz(34.0))
            .px(th.sz(12.0))
            .rounded(px(8.0))
            .bg(bg)
            .border_1()
            .border_color(border)
            .cursor(CursorStyle::PointingHand)
            .text_size(th.sz(13.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(fg)
            .whitespace_nowrap()
            .hover(move |s| s.bg(bg_hover))
            .active(move |s| s.bg(mix(th.surface2, bg_hover, 0.5)).pt(px(1.0)))
            .child(lt_icon(15.0, fg))
            .child(label)
    }
}

#[cfg(feature = "lastingtales")]
pub use imp::{
    LtState, lt_action_button, lt_icon, render_lastingtales_modal, render_settings_lastingtales,
};

#[cfg(not(feature = "lastingtales"))]
mod none {
    use crate::app::YeduApp;
    use gpui::Context;

    impl YeduApp {
        pub fn poll_lastingtales(&mut self, _cx: &mut Context<Self>) -> bool {
            false
        }
        pub fn lt_on_reader_close(&mut self, _book_id: &str, _spine: u32) {}
    }
}

#[cfg(all(test, not(feature = "lastingtales")))]
mod release_guard_tests {
    #[test]
    fn default_release_build_excludes_lastingtales_from_settings() {
        assert!(
            !crate::views::modals::settings_page_labels()
                .iter()
                .any(|label| label.eq_ignore_ascii_case("LastingTales")),
            "LastingTales must not appear in default/release builds until explicitly shipped"
        );
    }
}
