//! Pages, layouts and turning them.

use super::*;
use crate::reader_state::{PagePlace, page_at_chars, page_of_place, place_of_page};

impl YeduApp {
    /// Recompute paginated slices for the active chapter whenever viewport,
    /// layout, font size, line height, or chapter changes.
    pub fn ensure_reader_pages(
        &mut self,
        viewport: gpui::Size<gpui::Pixels>,
        window: &mut Window,
        cx: &gpui::App,
    ) {
        if let Some(open) = &mut self.store.open_book {
            let ch_idx = open
                .current_chapter
                .min(open.chapters.len().saturating_sub(1));
            if open.ensure_chapter_loaded(ch_idx) {
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
            }
        }
        let Some(open) = &self.store.open_book else {
            if !self.reader_pages_cache.is_empty() {
                self.reader_pages_cache = Arc::new(Vec::new());
            }
            self.reader_pages_cache_key = None;
            return;
        };
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let vw = f32::from(viewport.width).max(760.0);
        let vh = f32::from(viewport.height).max(520.0);
        // Available interior height of the tall paper sheet (top bar 44 + footer 34 + stage pad 16 + sheet pad 52 + border 2)
        let content_h = (vh - 148.0).max(260.0);
        let mscale = self.reader_prefs.margins.clamp(0.5, 1.8);
        let pad_single = (48.0 * mscale).round();
        let pad_spread = (38.0 * mscale).round();
        let custom_w = self
            .reader_prefs
            .page_width
            .unwrap_or(780.0)
            .clamp(480.0, 1120.0);
        let content_w = match self.reader_layout {
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::ContinuousScroll => {
                ((vw - 140.0).min(custom_w) - 2.0 - pad_single * 2.0).max(260.0)
            }
            ReaderLayoutMode::TwoPageSpread => {
                let spread_w = (vw - 128.0).min(1320.0);
                (((spread_w - 28.0) / 2.0) - pad_spread * 2.0).max(220.0)
            }
            ReaderLayoutMode::Vertical | ReaderLayoutMode::VisualNovel => 640.0,
        };
        // Bucket dimensions by 8px so slight resize jitter doesn't thrash
        let wb = (content_w / 8.0).round() as i32;
        let hb = (content_h / 8.0).round() as i32;
        let setter = crate::views::reader::measure::ParaSetter::of(self, open);
        let font_size = setter.font_size;
        let line_height = self.effective_reader_line_height();
        let fs10 = (font_size * 10.0).round() as u32;
        let lh100 = (line_height * 100.0).round() as u32;
        let set_key = setter.key();
        let ms100 = (mscale * 100.0).round() as u32;
        let pg100 = self
            .reader_prefs
            .paragraph_spacing
            .map(|v| (v * 100.0).round() as i32)
            .unwrap_or(-1);
        let pw_key = (custom_w / 8.0).round() as i32;
        if let Some((ref id, c, lay, kw, kh, kfs, klh, kms, kpg, kpw, kset)) =
            self.reader_pages_cache_key
            && id == &open.id
            && c == ch_idx
            && lay == self.reader_layout
            && kw == wb
            && kh == hb
            && kfs == fs10
            && klh == lh100
            && kms == ms100
            && kpg == pg100
            && kpw == pw_key
            && kset == set_key
            && !self.reader_pages_cache.is_empty()
        {
            self.resolve_pending_layout_para();
            self.resolve_pending_search_jump_for_pages();
            self.keep_page_place();
            return;
        }
        if self.reader_layout == ReaderLayoutMode::ContinuousScroll {
            return;
        }
        let chapter = &open.chapters[ch_idx];
        let measured = chapter.paragraphs.iter().map(String::len).sum::<usize>()
            <= crate::views::reader::measure::MEASURED_CHAPTER_BYTES;
        let pages = Arc::new(paginate_chapter_with_ko_indent(
            chapter,
            open.lang,
            content_w,
            content_h,
            font_size,
            line_height,
            self.reader_prefs.paragraph_spacing,
            self.reader_prefs.ko_indent,
            &mut |idx, width| {
                measured
                    .then(|| setter.measure(chapter, idx, width, window, cx))
                    .flatten()
            },
        ));
        self.reader_pages_cache = pages;
        self.reader_pages_cache_key = Some((
            open.id.clone(),
            ch_idx,
            self.reader_layout,
            wb,
            hb,
            fs10,
            lh100,
            ms100,
            pg100,
            pw_key,
            set_key,
        ));

        // Resolve saved character offset (`LeftAt.offset`) into the exact page index
        // for paginated layouts (works across font-size changes & pre-GPUI/Android places).
        if matches!(
            self.reader_layout,
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread
        ) && let Some(open) = &mut self.store.open_book
            && let Some(char_off) = open.pending_restore_offset.take()
        {
            open.current_page = page_at_chars(
                &self.reader_pages_cache,
                char_off as u64,
                self.reader_layout,
            );
        } else if let Some(open) = &mut self.store.open_book
            && let Some(place) = &mut self.page_place
            && matches!(
                self.reader_layout,
                ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread
            )
            && place.is_shown(&open.id, ch_idx, self.reader_layout, open.current_page)
        {
            // The pages have another size now: stay at the same words.
            place.page = page_of_place(&self.reader_pages_cache, place.at, self.reader_layout);
            open.current_page = place.page;
        }
        self.resolve_pending_layout_para();
        self.resolve_pending_search_jump_for_pages();
        self.keep_page_place();
    }

    /// Remember where the page shown begins, unless it is still the one that
    /// was found for a place further into it.
    fn keep_page_place(&mut self) {
        if !matches!(
            self.reader_layout,
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread
        ) {
            return;
        }
        let Some(open) = &self.store.open_book else {
            self.page_place = None;
            return;
        };
        let chapter = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let page = open.current_page;
        let kept = self
            .page_place
            .as_ref()
            .is_some_and(|p| p.is_shown(&open.id, chapter, self.reader_layout, page));
        if !kept {
            self.page_place = place_of_page(&self.reader_pages_cache, page).map(|at| PagePlace {
                book: open.id.clone(),
                chapter,
                layout: self.reader_layout,
                page,
                at,
                measure: [0; 3],
            });
        }
    }

    /// Turn to the page the voice of Read Aloud is on, within a sentence
    /// too. `para_idx` is the paragraph read. `true` if the page turned.
    pub(super) fn follow_spoken_page(&mut self, para_idx: usize) -> bool {
        use crate::reader_state::{SpokenPage, page_of_spoken_byte};
        let Some(open) = &mut self.store.open_book else {
            return false;
        };
        let chapter = open.current_chapter;
        // Narration without timings has no sentence: its paragraph's start.
        let (sentence, byte) = self
            .tts
            .voice_at()
            .filter(|(p, ..)| *p == para_idx)
            .and_then(|(_, r, fraction)| {
                let text = open.chapters.get(chapter)?.paragraphs.get(para_idx)?;
                let text = text.get(r.clone())?;
                let read = hanstat_media::audio::spoken_byte(text, fraction);
                Some((r.start, r.start + read))
            })
            .unwrap_or((0, 0));
        let spread = self.reader_layout == ReaderLayoutMode::TwoPageSpread;
        // Pages of another chapter are still there until the next frame.
        let (page, pages) = if self.reader_layout == ReaderLayoutMode::Vertical {
            if !matches!(&self.last_vertical_key, Some((id, c)) if *id == open.id && *c == chapter)
            {
                return false;
            }
            let page = self
                .last_vertical_para_byte_pages
                .iter()
                .rfind(|(p, r, _)| *p == para_idx && r.start <= byte)
                .map(|(_, _, page)| *page)
                .or_else(|| {
                    self.last_vertical_para_pages
                        .iter()
                        .find(|(p, _)| *p == para_idx)
                        .map(|(_, page)| *page)
                });
            (page, self.last_vertical_total_pages)
        } else {
            if !self
                .reader_pages_cache_key
                .as_ref()
                .is_some_and(|k| k.0 == open.id && k.1 == chapter && k.2 == self.reader_layout)
            {
                return false;
            }
            let page = page_of_spoken_byte(&self.reader_pages_cache, para_idx, byte);
            (page, self.reader_pages_cache.len())
        };
        let Some(page) = page else {
            return false;
        };
        let left = |page: usize| if spread { page - page % 2 } else { page };
        let now = SpokenPage {
            chapter,
            para_idx,
            sentence,
            pages,
            page: left(page),
        };
        let turn = now.turn_from(self.last_spoken_page, left(open.current_page));
        self.last_spoken_page = Some(now);
        if let Some(page) = turn {
            open.current_page = page;
        }
        turn.is_some()
    }

    pub(super) fn resolve_pending_layout_para(&mut self) {
        let Some(para) = self.pending_layout_para.take() else {
            return;
        };
        if matches!(
            self.reader_layout,
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread
        ) && !self.reader_pages_cache.is_empty()
        {
            let target = self
                .reader_pages_cache
                .iter()
                .position(|p| {
                    p.items.iter().any(|it| {
                        matches!(
                            it,
                            crate::reader_state::PageItem::Paragraph { para_idx, .. }
                            if *para_idx >= para
                        )
                    })
                })
                .unwrap_or(0);
            if let Some(b) = &mut self.store.open_book {
                b.current_page = if self.reader_layout == ReaderLayoutMode::TwoPageSpread {
                    target - (target % 2)
                } else {
                    target
                };
            }
        }
    }

    pub(super) fn resolve_pending_search_jump_for_pages(&mut self) {
        if !matches!(
            self.reader_layout,
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread
        ) {
            return;
        }
        let Some(open) = &mut self.store.open_book else {
            return;
        };
        if let Some(jump) = self.reader_pending_search_jump
            && jump.chapter == open.current_chapter
        {
            self.reader_pending_search_jump = None;
            let target = crate::reader_state::find_page_for_para_byte(
                &self.reader_pages_cache,
                jump.para_idx,
                jump.byte_offset,
            )
            .unwrap_or(0);
            let next_page = if self.reader_layout == ReaderLayoutMode::TwoPageSpread {
                target - (target % 2)
            } else {
                target
            };
            if next_page != open.current_page {
                open.current_page = next_page;
            }
        }
    }

    /// Ensure cached VN slides match the active book, chapter, and VN slicing options.
    pub fn ensure_vn_slides(&mut self) {
        let Some(open) = &self.store.open_book else {
            if !self.vn_slides_cache.is_empty() {
                self.vn_slides_cache = Arc::new(Vec::new());
            }
            self.vn_slides_cache_key = None;
            return;
        };
        if open.chapters.is_empty() {
            return;
        }
        let ch_idx = open.current_chapter.min(open.chapters.len() - 1);
        let vn = &self.reader_prefs.vn;
        let hit = matches!(
            &self.vn_slides_cache_key,
            Some((id, c, grp, kd))
                if id == &open.id
                    && *c == ch_idx
                    && *grp == vn.grouping
                    && *kd == vn.keep_dialogue
        );
        if !hit || self.vn_slides_cache.is_empty() {
            self.vn_slides_cache = Arc::new(crate::vn::build_vn_slides(
                &open.chapters[ch_idx],
                open.lang,
                vn,
            ));
            self.vn_slides_cache_key =
                Some((open.id.clone(), ch_idx, vn.grouping, vn.keep_dialogue));
        }
        if let Some(open) = &mut self.store.open_book
            && let Some(char_off) = open.pending_restore_offset.take()
        {
            let target = self
                .vn_slides_cache
                .iter()
                .rposition(|s| s.chars_before <= char_off as u64)
                .unwrap_or(0);
            open.current_page = target;
        }
        if self.reader_layout == ReaderLayoutMode::VisualNovel
            && let Some(open) = &mut self.store.open_book
            && let Some(jump) = self.reader_pending_search_jump
            && jump.chapter == open.current_chapter
        {
            self.reader_pending_search_jump = None;
            let target = self
                .vn_slides_cache
                .iter()
                .position(|slide| {
                    slide.fragments().iter().any(|f| {
                        f.para == jump.para_idx
                            && (f.source_start..f.source_start + f.display.len())
                                .contains(&jump.byte_offset)
                    })
                })
                .unwrap_or_else(|| crate::vn::slide_for_para(&self.vn_slides_cache, jump.para_idx));
            if target != open.current_page {
                open.current_page = target;
            }
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
        }
    }

    /// Number of characters currently visible on the active VN slide (or `None` when fully revealed).
    pub fn vn_visible_chars(&self) -> Option<usize> {
        if !self.reader_prefs.vn.typewriter {
            return None;
        }
        let started = self.vn_reveal_start?;
        let slide_idx = self
            .store
            .open_book
            .as_ref()
            .map(|b| b.current_page)
            .unwrap_or(0);
        let text = self.vn_slides_cache.get(slide_idx).and_then(|s| s.text())?;
        let total = text.chars().count();
        if total == 0 {
            return None;
        }
        let cps = self.reader_prefs.vn.reveal_cps.clamp(15.0, 120.0);
        let shown = ((started.elapsed().as_secs_f32() * cps).floor() as usize).max(1);
        if shown >= total { None } else { Some(shown) }
    }

    pub fn vn_is_revealing(&self) -> bool {
        self.vn_visible_chars().is_some()
    }

    /// Spawn a lightweight ~30 FPS refresh loop while VN typewriter reveal is active.
    pub fn start_vn_typewriter(&mut self, cx: &mut Context<Self>) {
        if !self.reader_prefs.vn.typewriter {
            self.vn_reveal_start = None;
            return;
        }
        let started = Instant::now();
        self.vn_reveal_start = Some(started);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                let cont = this
                    .update(cx, |app, cx| {
                        if app.vn_reveal_start != Some(started)
                            || app.route != Route::Reader
                            || app.reader_layout != ReaderLayoutMode::VisualNovel
                        {
                            return false;
                        }
                        if app.vn_is_revealing() {
                            cx.notify();
                            true
                        } else {
                            app.vn_reveal_start = None;
                            cx.notify();
                            false
                        }
                    })
                    .unwrap_or(false);
                if !cont {
                    break;
                }
            }
        })
        .detach();
    }

    /// 2-stage VN advance: restore hidden card -> finish typewriter reveal -> next slide.
    pub fn vn_advance(&mut self, cx: &mut Context<Self>) {
        if self.vn_card_hidden {
            self.vn_card_hidden = false;
            cx.notify();
            return;
        }
        if self.vn_is_revealing() {
            self.vn_reveal_start = None;
            cx.notify();
            return;
        }
        self.step_reader_page(1, cx);
        if self.reader_layout == ReaderLayoutMode::VisualNovel {
            self.start_vn_typewriter(cx);
            if self.reader_prefs.vn.voice_on_step && !self.vn_auto.running {
                let cur = self
                    .store
                    .open_book
                    .as_ref()
                    .map(|b| b.current_page)
                    .unwrap_or(0);
                self.vn_speak_slide_idx(cur, cx);
            }
        }
    }

    /// Jump directly to a VN slide in the current chapter (e.g. from ghost context or backlog).
    pub fn vn_jump_slide(&mut self, slide_idx: usize, cx: &mut Context<Self>) {
        self.ensure_vn_slides();
        let max_idx = self.vn_slides_cache.len().saturating_sub(1);
        let target = slide_idx.min(max_idx);
        if let Some(b) = &mut self.store.open_book {
            b.current_page = target;
            b.pending_restore_offset = None;
        }
        self.save_reading_position();
        self.vn_reveal_start = None;
        self.vn_card_hidden = false;
        self.vn_backlog_open = false;
        self.close_all_popups();
        self.dismiss_reader_translation();
        cx.notify();
    }

    /// Speak a single VN slide via Read Aloud and stop at its end.
    pub fn vn_speak_slide_idx(&mut self, slide_idx: usize, cx: &mut Context<Self>) {
        self.ensure_vn_slides();
        if self
            .vn_slides_cache
            .get(slide_idx)
            .and_then(|s| s.text())
            .is_none_or(|t| t.trim().is_empty())
        {
            self.tts.stop();
            return;
        }
        let Some(open) = &self.store.open_book else {
            return;
        };
        let book_id = open.id.clone();
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let ch = &open.chapters[ch_idx];
        let native = crate::tts_engine::NativeAudioCtx {
            book_path: open.path.clone(),
            epub: open.epub.clone(),
            spine_idx: ch.spine_idx,
            spine_href: ch.spine_href.clone(),
        };
        let open_lang = open.lang;
        let traditional = open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
        self.tts.config.pause_for_popup = self.tts_pause_for_popup;
        self.tts.start_chapter(
            book_id,
            ch_idx,
            self.vn_slides_cache
                .iter()
                .map(|s| s.text().unwrap_or_default().to_owned())
                .collect(),
            PlaybackScope::Only(slide_idx),
            open_lang,
            traditional,
            Some(native),
        );
        self.reader_tts_playing = self.tts.is_playing();
        cx.notify();
    }

    /// Toggle attached DuChinese spoiler on the current VN slide, or translate the current slide.
    pub fn vn_toggle_spoiler_or_translate(&mut self, cx: &mut Context<Self>) {
        self.ensure_vn_slides();
        let Some(open) = &self.store.open_book else {
            return;
        };
        let ch_idx = open.current_chapter;
        let slide_idx = open
            .current_page
            .min(self.vn_slides_cache.len().saturating_sub(1));
        let tr_lang = open.lang;
        if let Some(slide) = self.vn_slides_cache.get(slide_idx).cloned() {
            if !slide.spoilers().is_empty() {
                let any_hidden = slide
                    .spoilers()
                    .iter()
                    .any(|(pi, _)| !self.reader_revealed_spoilers.contains(&(ch_idx, *pi)));
                for (pi, _) in slide.spoilers() {
                    if any_hidden {
                        self.reader_revealed_spoilers.insert((ch_idx, *pi));
                    } else {
                        self.reader_revealed_spoilers.remove(&(ch_idx, *pi));
                    }
                }
                cx.notify();
                return;
            }
            if let Some(txt) = slide.text()
                && !txt.trim().is_empty()
            {
                self.translate_reader_sentence(txt.to_owned(), None, tr_lang, None, cx);
            }
        }
    }

    pub(super) fn open_book_is_ja(&self) -> bool {
        self.store
            .open_book
            .as_ref()
            .is_some_and(|b| b.lang.is_ja())
    }

    /// Japanese books keep a layout of their own (vertical by default);
    /// Chinese and Korean books share the one they always had.
    /// If the open book has an assigned reader preset, that preset takes precedence.
    pub fn apply_layout_for_open_book(&mut self) {
        if self.apply_book_preset_if_any() {
            return;
        }
        let want = if self.open_book_is_ja() {
            self.reader_layout_ja
        } else {
            self.reader_layout_main
        };
        if self.reader_layout != want {
            self.reader_layout = want;
            self.reader_pages_cache_key = None;
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.vn_backlog_open = false;
        }
    }

    /// Switch reader layout while preserving approximate paragraph position across modes.
    pub fn set_reader_layout(&mut self, next: ReaderLayoutMode, cx: &mut Context<Self>) {
        if self.reader_layout == next {
            return;
        }
        if self.vn_auto.running {
            self.stop_vn_auto();
        }
        // Determine current paragraph before switching.
        let cur_para: Option<usize> =
            self.store
                .open_book
                .as_ref()
                .and_then(|open| match self.reader_layout {
                    ReaderLayoutMode::VisualNovel => self
                        .vn_slides_cache
                        .get(open.current_page)
                        .and_then(|s| s.para_idx()),
                    ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => self
                        .reader_pages_cache
                        .get(open.current_page)
                        .and_then(|p| {
                            p.items.iter().find_map(|it| match it {
                                crate::reader_state::PageItem::Paragraph { para_idx, .. } => {
                                    Some(*para_idx)
                                }
                                _ => None,
                            })
                        }),
                    ReaderLayoutMode::ContinuousScroll => {
                        self.reader_scroll_list.as_ref().and_then(|(_, ls)| {
                            let ch = open.chapters.get(open.current_chapter)?;
                            let top_ix = ls.logical_scroll_top().item_ix.saturating_sub(1);
                            ch.blocks.iter().skip(top_ix).find_map(|b| match b {
                                crate::store::ChapterBlock::Paragraph { para_idx, .. } => {
                                    Some(*para_idx)
                                }
                                _ => None,
                            })
                        })
                    }
                    ReaderLayoutMode::Vertical => self
                        .last_vertical_para_pages
                        .iter()
                        .find(|(_, pg)| *pg == open.current_page)
                        .map(|(p, _)| *p),
                });

        self.reader_layout = next;
        if self.open_book_is_ja() {
            self.reader_layout_ja = next;
        } else {
            self.reader_layout_main = next;
        }
        self.reader_pages_cache_key = None;
        self.vn_reveal_start = None;
        self.vn_card_hidden = false;
        self.vn_backlog_open = false;
        self.pending_layout_para = None;

        if let Some(para) = cur_para {
            if next == ReaderLayoutMode::VisualNovel {
                self.ensure_vn_slides();
                let target = crate::vn::slide_for_para(&self.vn_slides_cache, para);
                if let Some(b) = &mut self.store.open_book {
                    b.current_page = target;
                }
            } else if matches!(
                next,
                ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread
            ) {
                self.pending_layout_para = Some(para);
            } else if next == ReaderLayoutMode::ContinuousScroll
                && let Some(open) = &self.store.open_book
                && let Some(ch) = open.chapters.get(open.current_chapter)
                && let Some(bi) = ch.blocks.iter().position(|b| {
                    matches!(
                        b,
                        crate::store::ChapterBlock::Paragraph { para_idx, .. } if *para_idx >= para
                    )
                })
                && let Some((_, ls)) = &self.reader_scroll_list
            {
                ls.scroll_to_reveal_item(bi + 1);
            }
        }

        self.save_reader_prefs();
        self.save_reading_position();
        self.close_all_popups();
        cx.notify();
    }

    /// Re-slice VN chapter after grouping/keep_dialogue changes while keeping current paragraph.
    pub fn update_vn_slicing(&mut self, cx: &mut Context<Self>) {
        let current = self.store.open_book.as_ref().map_or(0, |b| b.current_page);
        let old = &self.vn_slides_cache;
        let anchor = old
            .get(current)
            .and_then(|s| s.fragments().first())
            .cloned();
        let special = old
            .iter()
            .take(current)
            .filter(|s| s.fragments().is_empty())
            .count();
        self.stop_vn_auto();
        self.vn_slides_cache_key = None;
        self.ensure_vn_slides();
        let target = if let Some(anchor) = anchor {
            self.vn_slides_cache.iter().position(|s| {
                s.fragments().iter().any(|f| {
                    f.para == anchor.para
                        && (f.source_start..f.source_start + f.display.len())
                            .contains(&anchor.source_start)
                })
            })
        } else {
            self.vn_slides_cache
                .iter()
                .enumerate()
                .filter(|(_, s)| s.fragments().is_empty())
                .nth(special)
                .map(|(i, _)| i)
        }
        .unwrap_or(0);
        if let Some(b) = &mut self.store.open_book {
            b.current_page = target;
        }
        self.vn_reveal_start = None;
        self.save_reader_prefs();
        self.save_reading_position();
        cx.notify();
    }

    /// Turn pages cleanly inside the current chapter, seamlessly crossing chapter
    /// boundaries and recording read characters for live reading speed.
    pub fn step_reader_page(&mut self, dir: isize, cx: &mut Context<Self>) {
        if self.reader_layout == ReaderLayoutMode::VisualNovel {
            self.ensure_vn_slides();
        }
        let Some(open) = &self.store.open_book else {
            return;
        };
        let total_chapters = open.chapters.len();
        if total_chapters == 0 {
            return;
        }
        let ch_idx = open.current_chapter.min(total_chapters - 1);
        let total_pages = match self.reader_layout {
            ReaderLayoutMode::VisualNovel => self.vn_slides_cache.len().max(1),
            ReaderLayoutMode::Vertical => {
                if self
                    .last_vertical_key
                    .as_ref()
                    .is_some_and(|(id, c)| id == &open.id && *c == ch_idx)
                {
                    self.last_vertical_total_pages.max(1)
                } else {
                    let col_chars = 24usize;
                    let cols: usize = open.chapters[ch_idx]
                        .paragraphs
                        .iter()
                        .map(|p| (p.chars().count() + 2).div_ceil(col_chars).max(1))
                        .sum();
                    cols.div_ceil(18).max(1)
                }
            }
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => {
                self.reader_pages_cache.len().max(1)
            }
            ReaderLayoutMode::ContinuousScroll => 1,
        };
        let step: isize = if self.reader_layout == ReaderLayoutMode::TwoPageSpread {
            dir * 2
        } else {
            dir
        };
        let cur_page = open.current_page.min(total_pages - 1);
        let target = cur_page as isize + step;
        let can_count = self.reader_timer.can_count_chars(self.reader_tts_playing)
            && self.reader_peek_return.is_none();
        let tts_playing = self.reader_tts_playing;
        let chapter_lang = open.lang;

        // Precompute page/block char counts before mutating `open_book` or un-idling.
        let page_chars_at = |idx: usize| -> u64 {
            match self.reader_layout {
                ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => self
                    .reader_pages_cache
                    .get(idx)
                    .map(|p| p.chars_on_page)
                    .unwrap_or(0),
                ReaderLayoutMode::VisualNovel => self
                    .vn_slides_cache
                    .get(idx)
                    .map(|s| s.chars_on_slide)
                    .unwrap_or(0),
                ReaderLayoutMode::Vertical => {
                    (open.chapters[ch_idx].char_count as u64) / (total_pages as u64).max(1)
                }
                ReaderLayoutMode::ContinuousScroll => 0,
            }
        };
        let remaining_scroll_chars = if self.reader_layout == ReaderLayoutMode::ContinuousScroll {
            let chapter = &open.chapters[ch_idx];
            let hw = *self
                .reader_timer
                .scroll_high_water
                .get(&ch_idx)
                .unwrap_or(&0);
            let mut rem = 0u64;
            for blk in chapter.blocks.get(hw..).unwrap_or(&[]) {
                match blk {
                    crate::store::ChapterBlock::Heading {
                        text, uncounted, ..
                    } if !*uncounted => {
                        rem += crate::reader_state::count_counted_chars(text, chapter_lang);
                    }
                    crate::store::ChapterBlock::Paragraph {
                        para_idx,
                        uncounted,
                        ..
                    } if !*uncounted => {
                        if let Some(p) = chapter.paragraphs.get(*para_idx) {
                            rem += crate::reader_state::count_counted_chars(p, chapter_lang);
                        }
                    }
                    _ => {}
                }
            }
            (rem, chapter.blocks.len())
        } else {
            (0, 0)
        };

        // Always mark activity so an idle timer resumes on the next page, but only
        // credit/uncredit characters if the timer was actively running before this turn.
        self.reader_timer.note_activity();
        if can_count {
            if dir > 0 {
                let will_advance = target < total_pages as isize || ch_idx + 1 < total_chapters;
                let credit_end_of_book = !will_advance && !self.reader_timer.credited_finish;
                if will_advance || credit_end_of_book {
                    let vertical = if self
                        .last_vertical_key
                        .as_ref()
                        .is_some_and(|(book, ch)| book == &open.id && *ch == ch_idx)
                    {
                        self.last_vertical_para_byte_pages.as_slice()
                    } else {
                        &[]
                    };
                    let pages = if self.reader_layout == ReaderLayoutMode::TwoPageSpread {
                        2
                    } else {
                        1
                    };
                    crate::reader_history::Capture {
                        timer: &self.reader_timer,
                        foreground: self.history_foreground == Some(true),
                        peek: self.reader_peek_return.is_some(),
                        book: &open.id,
                        lang: open.lang,
                        index: ch_idx,
                    }
                    .forward(
                        crate::reader_history::Pages {
                            layout: self.reader_layout,
                            chapter: &open.chapters[ch_idx],
                            pages: &self.reader_pages_cache,
                            slides: &self.vn_slides_cache,
                            vertical,
                        },
                        cur_page..(cur_page + pages).min(total_pages),
                    );
                    if credit_end_of_book {
                        self.reader_timer.credited_finish = true;
                    }
                    match self.reader_layout {
                        ReaderLayoutMode::TwoPageSpread => {
                            let c0 = page_chars_at(cur_page);
                            self.reader_timer
                                .credit_page_once(ch_idx, cur_page, c0, tts_playing);
                            if cur_page + 1 < total_pages {
                                let c1 = page_chars_at(cur_page + 1);
                                self.reader_timer.credit_page_once(
                                    ch_idx,
                                    cur_page + 1,
                                    c1,
                                    tts_playing,
                                );
                            }
                        }
                        ReaderLayoutMode::ContinuousScroll => {
                            let (rem, total_blocks) = remaining_scroll_chars;
                            self.reader_timer.add_chars(rem);
                            self.reader_timer
                                .scroll_high_water
                                .insert(ch_idx, total_blocks);
                        }
                        _ => {
                            let c = page_chars_at(cur_page);
                            self.reader_timer
                                .credit_page_once(ch_idx, cur_page, c, tts_playing);
                        }
                    }
                }
            } else if dir < 0 && target >= 0 {
                let prev_page = target as usize;
                match self.reader_layout {
                    ReaderLayoutMode::TwoPageSpread => {
                        let c0 = page_chars_at(prev_page);
                        self.reader_timer
                            .uncredit_page(ch_idx, prev_page, c0, tts_playing);
                        if prev_page + 1 < total_pages {
                            let c1 = page_chars_at(prev_page + 1);
                            self.reader_timer
                                .uncredit_page(ch_idx, prev_page + 1, c1, tts_playing);
                        }
                    }
                    ReaderLayoutMode::ContinuousScroll => {}
                    _ => {
                        let c = page_chars_at(prev_page);
                        self.reader_timer
                            .uncredit_page(ch_idx, prev_page, c, tts_playing);
                    }
                }
            }
        } else if dir > 0 && self.reader_layout == ReaderLayoutMode::ContinuousScroll {
            // Advance high-water mark while paused/TTS so resuming doesn't retroactively count skipped text.
            self.reader_timer
                .scroll_high_water
                .insert(ch_idx, remaining_scroll_chars.1);
        }

        if target >= 0 && (target as usize) < total_pages {
            if let Some(b) = &mut self.store.open_book {
                b.current_page = target as usize;
                b.pending_restore_offset = None;
            }
            self.save_reading_position();
            self.vn_reveal_start = None;
            self.close_all_popups();
            self.dismiss_reader_translation();
            cx.notify();
        } else if target >= total_pages as isize {
            // Advance to next chapter, page 0
            if ch_idx + 1 < total_chapters {
                if let Some(b) = &mut self.store.open_book {
                    b.current_chapter = ch_idx + 1;
                    b.current_page = 0;
                    b.pending_restore_offset = None;
                }
                self.ensure_chapter_images_async(ch_idx + 1, cx);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
                self.save_reading_position();
                self.vn_reveal_start = None;
                self.close_all_popups();
                self.dismiss_reader_translation();
                cx.notify();
            }
        } else if ch_idx > 0 {
            // Go back to previous chapter's last page (usize::MAX clamps cleanly on next render)
            if let Some(b) = &mut self.store.open_book {
                b.current_chapter = ch_idx - 1;
                b.current_page = usize::MAX;
                b.pending_restore_offset = None;
            }
            self.ensure_chapter_images_async(ch_idx - 1, cx);
            self.reader_pages_cache_key = None;
            self.vn_slides_cache_key = None;
            self.reader_scroll_list = None;
            self.save_reading_position();
            self.vn_reveal_start = None;
            self.close_all_popups();
            self.dismiss_reader_translation();
            cx.notify();
        }
    }

    #[allow(dead_code)]
    pub fn step_reader_chapter(&mut self, delta: isize, cx: &mut Context<Self>) {
        let mut need_imgs: Option<usize> = None;
        if let Some(b) = &mut self.store.open_book {
            let max = b.chapters.len().saturating_sub(1);
            let cur_ch = b.current_chapter;
            let next = (cur_ch as isize + delta).clamp(0, max as isize) as usize;
            if next != cur_ch {
                let can_count = self.reader_timer.can_count_chars(self.reader_tts_playing)
                    && self.reader_peek_return.is_none();
                self.reader_timer.note_activity();
                if delta > 0
                    && can_count
                    && self.reader_layout == ReaderLayoutMode::ContinuousScroll
                    && let Some(ch) = b.chapters.get(cur_ch)
                {
                    let hw = *self
                        .reader_timer
                        .scroll_high_water
                        .get(&cur_ch)
                        .unwrap_or(&0);
                    crate::reader_history::Capture {
                        timer: &self.reader_timer,
                        foreground: self.history_foreground == Some(true),
                        peek: self.reader_peek_return.is_some(),
                        book: &b.id,
                        lang: b.lang,
                        index: cur_ch,
                    }
                    .scroll(ch, ch.blocks.len());
                    let mut rem = 0u64;
                    for blk in ch.blocks.get(hw..).unwrap_or(&[]) {
                        match blk {
                            crate::store::ChapterBlock::Heading {
                                text, uncounted, ..
                            } if !*uncounted => {
                                rem += crate::reader_state::count_counted_chars(text, b.lang);
                            }
                            crate::store::ChapterBlock::Paragraph {
                                para_idx,
                                uncounted,
                                ..
                            } if !*uncounted => {
                                if let Some(p) = ch.paragraphs.get(*para_idx) {
                                    rem += crate::reader_state::count_counted_chars(p, b.lang);
                                }
                            }
                            _ => {}
                        }
                    }
                    self.reader_timer.add_chars(rem);
                    self.reader_timer
                        .scroll_high_water
                        .insert(cur_ch, ch.blocks.len());
                }
                b.current_chapter = next;
                b.current_page = 0;
                b.pending_restore_offset = None;
                need_imgs = Some(next);
                self.active_lookup = None;
                self.popup_children.clear();
                if let Some(tr) = self.reader_translation.take() {
                    tr.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                cx.notify();
            }
        }
        if let Some(ch) = need_imgs {
            self.finish_history_lookup();
            if self.reader_peek_return.is_none() {
                self.save_reading_position();
            }
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    pub fn nested_list_scroll(&self, id: &'static str) -> gpui::UniformListScrollHandle {
        self.nested_list_scrolls
            .borrow_mut()
            .entry(id)
            .or_default()
            .clone()
    }
}
