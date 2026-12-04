//! Reader sentence and selection translation with Hy-MT3-1.8B on llama.cpp.
//! The card streams results, uses nearby sentences as context, and caches
//! translations for the session.

use super::popup;
use super::theme::{self, Theme};
use super::tree::Chapter;
use crate::icons;
use eframe::egui::{self, Color32, Pos2, Rect, RichText, pos2, vec2};
use hanstat::llm::{self, CpuReason, RunInfo, TranslateEvent};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

/// Maximum characters of preceding context sent alongside the target text.
const MAX_CONTEXT_CHARS: usize = 300;
/// Number of preceding sentences included as context when available.
const CONTEXT_SENTENCES: usize = 2;

/// A sentence or selection to translate.
#[derive(Clone, Debug)]
pub(super) struct Request {
    pub spine: usize,
    pub range: Range<u32>,
    pub text: String,
    pub context: Option<String>,
    pub korean: bool,
    pub click_pos: Pos2,
}

/// Extract clean text from `chars[range]` (dropping `'\0'` block markers and
/// normalizing whitespace).
pub(super) fn clean_slice(chars: &[char], range: Range<u32>) -> String {
    let start = (range.start as usize).min(chars.len());
    let end = (range.end as usize).min(chars.len());
    if start >= end {
        return String::new();
    }
    let mut out = String::new();
    let mut prev_nl = false;
    for &c in &chars[start..end] {
        if c == '\0' || c == '\n' {
            if !out.is_empty() && !prev_nl {
                out.push('\n');
                prev_nl = true;
            }
        } else {
            out.push(c);
            prev_nl = false;
        }
    }
    out.trim().to_owned()
}

/// Up to [`CONTEXT_SENTENCES`] preceding sentences before `start_src` from the
/// same chapter, capped at [`MAX_CONTEXT_CHARS`] characters.
pub(super) fn preceding_context(
    chars: &[char],
    sentences: &[Range<u32>],
    start_src: u32,
) -> Option<String> {
    let idx = sentences.partition_point(|r| r.end <= start_src);
    if idx == 0 {
        return None;
    }
    let from = idx.saturating_sub(CONTEXT_SENTENCES);
    let parts: Vec<String> = sentences[from..idx]
        .iter()
        .map(|r| clean_slice(chars, r.clone()))
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }
    let joined = parts.join("\n");
    let count = joined.chars().count();
    let trimmed = if count > MAX_CONTEXT_CHARS {
        let skip = count - MAX_CONTEXT_CHARS;
        joined
            .char_indices()
            .nth(skip)
            .map_or(joined.as_str(), |(i, _)| &joined[i..])
            .trim()
            .to_owned()
    } else {
        joined
    };
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Build a translation [`Request`] for `range` in `ch`.
pub(super) fn build_request(
    ch: &Chapter,
    spine: usize,
    range: Range<u32>,
    sentences: &[Range<u32>],
    click_pos: Pos2,
) -> Option<Request> {
    let text = clean_slice(&ch.chars, range.clone());
    if text.is_empty() {
        return None;
    }
    let context = preceding_context(&ch.chars, sentences, range.start);
    Some(Request {
        spine,
        range,
        text,
        context,
        korean: ch.korean,
        click_pos,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    text: String,
    context: Option<String>,
    korean: bool,
}

enum Msg {
    DownloadProgress { done: u64, total: u64 },
    DownloadFailed(String),
    Starting,
    Ready(RunInfo),
    Delta(String),
    Done { text: String, info: RunInfo },
    Failed(String),
}

enum Phase {
    NeedsDownload { size: u64 },
    Downloading { done: u64, total: u64 },
    Loading,
    Translating { text: String, info: Option<RunInfo> },
    Done { text: String, info: Option<RunInfo> },
    Failed(String),
}

struct Active {
    req: Request,
    phase: Phase,
    cancel: Arc<AtomicBool>,
    rx: Option<Receiver<Msg>>,
    rect: Option<Rect>,
    copied_until: f64,
}

impl Active {
    /// Returns true when the reader requests a download or retry.
    fn body(&self, ui: &mut egui::Ui, th: &Theme, size: f32) -> bool {
        // Compact muted source line so it's clear what is translated.
        let src_preview = preview_source(&self.req.text, 120);
        ui.label(RichText::new(src_preview).size(size * 0.85).color(th.muted));
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        match &self.phase {
            Phase::NeedsDownload { size: bytes } => {
                ui.label(
                    RichText::new(
                        "Local translation uses Hy-MT3-1.8B. Download once to translate offline?",
                    )
                    .size(size * 0.92)
                    .color(th.text),
                );
                ui.add_space(8.0);
                let gb = *bytes as f64 / 1e9;
                if ui
                    .button(icons::text(
                        ui.ctx(),
                        icons::DOWNLOAD,
                        &format!("Download ({gb:.1} GB)"),
                        size * 0.9,
                    ))
                    .clicked()
                {
                    return true;
                }
            }
            Phase::Downloading { done, total } => {
                let t = (*total).max(1);
                ui.label(
                    RichText::new("Downloading Hy-MT3-1.8B…")
                        .size(size * 0.92)
                        .color(th.text),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::ProgressBar::new(*done as f32 / t as f32)
                        .desired_width(ui.available_width())
                        .text(format!(
                            "{:.2} of {:.1} GB",
                            *done as f64 / 1e9,
                            t as f64 / 1e9
                        )),
                );
            }
            Phase::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new("Loading local model…")
                            .size(size * 0.95)
                            .color(th.subtle),
                    );
                });
            }
            Phase::Translating { text, .. } if text.is_empty() => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new("Translating…")
                            .size(size * 0.95)
                            .color(th.subtle),
                    );
                });
            }
            Phase::Translating { text, .. } | Phase::Done { text, .. } => {
                ui.label(RichText::new(text).size(size).color(th.text));
            }
            Phase::Failed(err) => {
                ui.label(RichText::new(err).size(size * 0.9).color(th.red));
                ui.add_space(6.0);
                if ui.button("Retry").clicked() {
                    return true;
                }
            }
        }
        false
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Reader-owned translation state and session cache.
#[derive(Default)]
pub(super) struct Translator {
    active: Option<Active>,
    cache: HashMap<CacheKey, (String, Option<RunInfo>)>,
    /// Screen bounding box of the highlighted sentence this frame (filled by reader).
    pub anchor: Option<Rect>,
}

impl Translator {
    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }

    pub fn close(&mut self) {
        self.active = None;
        self.anchor = None;
    }

    pub fn contains(&self, p: Pos2) -> bool {
        self.active
            .as_ref()
            .and_then(|a| a.rect)
            .is_some_and(|r| r.contains(p))
    }

    /// Highlighted range on the open chapter, if any.
    pub fn highlight(&self, spine: usize) -> Option<Range<u32>> {
        self.active
            .as_ref()
            .filter(|a| a.req.spine == spine)
            .map(|a| a.req.range.clone())
    }

    /// Open the translation card for `req` (reusing the session cache if already
    /// translated, asking before downloading on first use, or translating right away).
    pub fn start(&mut self, req: Request, ctx: &egui::Context) {
        let key = CacheKey {
            text: req.text.clone(),
            context: req.context.clone(),
            korean: req.korean,
        };
        if let Some((text, info)) = self.cache.get(&key).cloned() {
            self.active = Some(Active {
                req,
                phase: Phase::Done { text, info },
                cancel: Arc::new(AtomicBool::new(false)),
                rx: None,
                rect: None,
                copied_until: 0.0,
            });
            ctx.request_repaint();
            return;
        }
        if !llm::supported() {
            self.active = Some(Active {
                req,
                phase: Phase::Failed("Local translation is not available on this platform.".into()),
                cancel: Arc::new(AtomicBool::new(false)),
                rx: None,
                rect: None,
                copied_until: 0.0,
            });
            ctx.request_repaint();
            return;
        }
        let dl_size = llm::Task::Translation.download_size();
        if dl_size > 0 {
            self.active = Some(Active {
                req,
                phase: Phase::NeedsDownload { size: dl_size },
                cancel: Arc::new(AtomicBool::new(false)),
                rx: None,
                rect: None,
                copied_until: 0.0,
            });
            ctx.request_repaint();
            return;
        }
        self.launch_worker(req, false, ctx);
    }

    fn launch_worker(&mut self, req: Request, download_first: bool, ctx: &egui::Context) {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let cancel_bg = cancel.clone();
        let target = req.text.clone();
        let context = req.context.clone();
        let korean = req.korean;
        let ctx_bg = ctx.clone();

        let initial_phase = if download_first {
            Phase::Downloading {
                done: 0,
                total: llm::Task::Translation.download_size().max(1),
            }
        } else {
            Phase::Translating {
                text: String::new(),
                info: None,
            }
        };

        let _ = std::thread::Builder::new()
            .name("reader-translate".into())
            .spawn(move || {
                let send = |msg: Msg| {
                    let _ = tx.send(msg);
                    ctx_bg.request_repaint();
                };
                if download_first {
                    let res = llm::Task::Translation.download(&|done, total| {
                        send(Msg::DownloadProgress { done, total });
                    });
                    if let Err(e) = res {
                        send(Msg::DownloadFailed(e));
                        return;
                    }
                    if cancel_bg.load(Ordering::Relaxed) {
                        return;
                    }
                }
                let res = llm::translate_stream_for(
                    &target,
                    context.as_deref(),
                    korean,
                    &cancel_bg,
                    |ev| match ev {
                        TranslateEvent::Starting => send(Msg::Starting),
                        TranslateEvent::Ready(info) => send(Msg::Ready(info)),
                        TranslateEvent::Delta(piece) => send(Msg::Delta(piece)),
                    },
                );
                if cancel_bg.load(Ordering::Relaxed) {
                    return;
                }
                match res {
                    Ok((text, info)) => send(Msg::Done { text, info }),
                    Err(e) if !e.is_empty() => send(Msg::Failed(e)),
                    Err(_) => {}
                }
            });

        self.active = Some(Active {
            req,
            phase: initial_phase,
            cancel,
            rx: Some(rx),
            rect: None,
            copied_until: 0.0,
        });
        ctx.request_repaint();
    }

    /// Drain worker messages. Call once per frame before drawing.
    pub fn poll(&mut self) {
        let Some(active) = &mut self.active else {
            return;
        };
        let mut finished = false;
        let mut cache_entry: Option<(CacheKey, String, Option<RunInfo>)> = None;
        if let Some(rx) = &active.rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    Msg::DownloadProgress { done, total } => {
                        active.phase = Phase::Downloading { done, total };
                    }
                    Msg::DownloadFailed(e) => {
                        active.phase = Phase::Failed(format!("Download failed: {e}"));
                        finished = true;
                    }
                    Msg::Starting => {
                        active.phase = Phase::Loading;
                    }
                    Msg::Ready(info) => match &mut active.phase {
                        Phase::Translating { info: cur, .. } => *cur = Some(info),
                        _ => {
                            active.phase = Phase::Translating {
                                text: String::new(),
                                info: Some(info),
                            };
                        }
                    },
                    Msg::Delta(piece) => match &mut active.phase {
                        Phase::Translating { text, .. } => text.push_str(&piece),
                        _ => {
                            active.phase = Phase::Translating {
                                text: piece,
                                info: None,
                            };
                        }
                    },
                    Msg::Done { text, info } => {
                        let key = CacheKey {
                            text: active.req.text.clone(),
                            context: active.req.context.clone(),
                            korean: active.req.korean,
                        };
                        cache_entry = Some((key, text.clone(), Some(info.clone())));
                        active.phase = Phase::Done {
                            text,
                            info: Some(info),
                        };
                        finished = true;
                    }
                    Msg::Failed(e) => {
                        active.phase = Phase::Failed(e);
                        finished = true;
                    }
                }
            }
        }
        if finished {
            active.rx = None;
        }
        if let Some((k, text, info)) = cache_entry {
            self.cache.insert(k, (text, info));
        }
    }

    /// Draw the translation card, updating its saved size when the grip is dragged.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        popup_theme_id: &str,
        base_size: f32,
        saved_size: &mut Option<[f32; 2]>,
        now: f64,
    ) {
        if self.active.is_none() {
            return;
        }
        let th = if popup_theme_id == popup::SAME_AS_PAGES {
            (*theme::get(ctx)).clone()
        } else {
            theme::resolve(ctx, popup_theme_id)
        };
        let screen = crate::palette::popup_bounds(ctx).shrink(4.0);
        let size = (base_size * 0.82).clamp(13.0, 17.0);
        let max_w = screen.width().max(32.0);
        let min_w = 280.0_f32.min(max_w);
        let default_w = (size * 26.0).clamp(min_w, max_w);
        let width = saved_size.map_or(default_w, |s| s[0]).clamp(min_w, max_w);

        let anchor = self.anchor.unwrap_or_else(|| {
            let p = self.active.as_ref().unwrap().req.click_pos;
            Rect::from_center_size(p, vec2(4.0, 4.0))
        });
        let above = anchor.top() - screen.top() - 6.0;
        let below = screen.bottom() - anchor.bottom() - 6.0;
        let down = below >= 200.0 || below >= above;
        let max_h = (if down { below } else { above })
            .max(110.0)
            .min(screen.height().max(32.0));
        let min_h = 110.0_f32.min(max_h);
        let height = saved_size
            .map_or(screen.height() * 0.5, |s| s[1])
            .clamp(min_h, max_h);
        // Choose the grip from the initial placement so dragging cannot flip it.
        let left = anchor.left() + default_w > screen.right();
        let x = if left {
            (anchor.left() + default_w).min(screen.right()) - width
        } else {
            anchor.left()
        };
        let pos = pos2(
            x.clamp(screen.left(), (screen.right() - width).max(screen.left())),
            if down {
                anchor.bottom() + 6.0
            } else {
                anchor.top() - 6.0
            },
        );
        let pivot = if down {
            egui::Align2::LEFT_TOP
        } else {
            egui::Align2::LEFT_BOTTOM
        };
        let mut resized = None;
        let mut close_clicked = false;
        let mut start_clicked = false;

        let border = theme::mix(th.text, th.page, 0.22);
        let bg = if th.dark {
            theme::mix(th.page, th.bar, 0.45)
        } else {
            th.page
        };

        let active = self.active.as_mut().unwrap();
        let area = egui::Area::new(egui::Id::unique("reader-translate-popup"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .fixed_pos(pos)
            .pivot(pivot)
            .constrain_to(screen)
            .show(ctx, |ui| {
                *ui.visuals_mut() = th.visuals();
                super::fonts::fix_text(ui);
                let frame = egui::Frame::new()
                    .fill(bg)
                    .stroke(egui::Stroke::new(1.0, border))
                    .corner_radius(8)
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 4],
                        blur: 18,
                        spread: 0,
                        color: Color32::from_black_alpha(if th.dark { 90 } else { 40 }),
                    })
                    .inner_margin(egui::Margin::symmetric(12, 10));
                let inner = vec2(width, height) - frame.total_margin().sum();
                let frame = frame.show(ui, |ui| {
                    ui.set_width(inner.x.max(1.0));
                    ui.set_max_height(inner.y.max(1.0));
                    if saved_size.is_some() {
                        ui.set_min_height(inner.y.max(1.0));
                    }

                    // Header: title + optional CPU note + Copy & Close buttons.
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Translation")
                                .size(size * 0.85)
                                .strong()
                                .color(th.subtle),
                        );
                        if let Some(note) = cpu_badge(&active.phase) {
                            ui.label(RichText::new(note).size(size * 0.78).color(th.muted));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(icons::glyph(ctx, icons::X, false))
                                        .frame(false),
                                )
                                .on_hover_text("Close (Esc)")
                                .clicked()
                            {
                                close_clicked = true;
                            }
                            if let Some(copyable) = translation_text(&active.phase)
                                && !copyable.is_empty()
                            {
                                let copied = now < active.copied_until;
                                let lbl = if copied { "Copied" } else { "Copy" };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(lbl).size(size * 0.82).color(if copied {
                                                th.accent
                                            } else {
                                                th.subtle
                                            }),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    ctx.copy_text(copyable.to_owned());
                                    active.copied_until = now + 1.5;
                                }
                            }
                        });
                    });

                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("reader-translate-scroll")
                        .auto_shrink([false, saved_size.is_none()])
                        .min_scrolled_height(1.0)
                        .max_height(ui.available_height().max(1.0))
                        .show(ui, |ui| {
                            start_clicked = active.body(ui, &th, size);
                        });
                });
                let rect = frame.response.rect;
                if let Some(delta) = popup::resize_grip(ui, rect, left, down, border, th.subtle) {
                    resized = Some([
                        (rect.width() + delta.x).clamp(min_w, max_w),
                        (rect.height() + delta.y).clamp(min_h, max_h),
                    ]);
                }
            });
        if let Some(new_size) = resized {
            *saved_size = Some(new_size);
            ctx.request_repaint();
        }
        active.rect = Some(area.response.rect);

        if close_clicked {
            self.close();
        } else if start_clicked {
            let req = self.active.as_ref().unwrap().req.clone();
            let dl = llm::Task::Translation.download_size() > 0;
            self.launch_worker(req, dl, ctx);
        }
    }
}

fn translation_text(phase: &Phase) -> Option<&str> {
    match phase {
        Phase::Translating { text, .. } | Phase::Done { text, .. } => Some(text.as_str()),
        _ => None,
    }
}

fn cpu_badge(phase: &Phase) -> Option<&'static str> {
    let info = match phase {
        Phase::Translating { info, .. } | Phase::Done { info, .. } => info.as_ref()?,
        _ => return None,
    };
    if info.placement.is_some() {
        return None;
    }
    Some(match info.cpu_reason {
        CpuReason::GpuBusyWithTts => "· CPU (local voice on GPU)",
        CpuReason::LowMemory => "· CPU (low memory)",
        _ => "· CPU",
    })
}

fn preview_source(s: &str, max_chars: usize) -> String {
    let single = s.replace('\n', " ");
    let count = single.chars().count();
    if count <= max_chars {
        return single;
    }
    let cut = single
        .char_indices()
        .nth(max_chars)
        .map_or(single.len(), |(i, _)| i);
    format!("{}…", &single[..cut])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_slice_strips_block_markers() {
        let chars: Vec<char> = "第一句。\0\0第二句。\n第三句。".chars().collect();
        assert_eq!(
            clean_slice(&chars, 0..chars.len() as u32),
            "第一句。\n第二句。\n第三句。"
        );
    }

    #[test]
    fn preceding_context_takes_up_to_two_sentences() {
        let text = "第一句。第二句。第三句。第四句。";
        let chars: Vec<char> = text.chars().collect();
        let sents = vec![0..4, 4..8, 8..12, 12..16];
        assert_eq!(preceding_context(&chars, &sents, 0), None);
        assert_eq!(
            preceding_context(&chars, &sents, 4).as_deref(),
            Some("第一句。")
        );
        assert_eq!(
            preceding_context(&chars, &sents, 12).as_deref(),
            Some("第二句。\n第三句。")
        );
    }

    #[test]
    fn corner_drag_resizes_the_translation_in_both_directions() {
        for (anchor, direction) in [(pos2(80.0, 80.0), 1.0), (pos2(920.0, 720.0), -1.0)] {
            let ctx = egui::Context::default();
            crate::install_fonts(&ctx);
            let mut translator = Translator::default();
            let req = Request {
                spine: 0,
                range: 0..1,
                text: "好".into(),
                context: None,
                korean: false,
                click_pos: anchor,
            };
            translator.cache.insert(
                CacheKey {
                    text: req.text.clone(),
                    context: None,
                    korean: false,
                },
                (
                    "Long enough to wrap across multiple lines. ".repeat(80),
                    None,
                ),
            );
            translator.start(req, &ctx);
            let mut saved = None;
            let mut frame = |events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        events,
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0))),
                        ..Default::default()
                    },
                    |_| translator.ui(&ctx, popup::SAME_AS_PAGES, 18.0, &mut saved, 0.0),
                );
                output.textures_delta.clear();
                translator.active.as_ref().unwrap().rect.unwrap()
            };
            frame(vec![]);
            let before = frame(vec![]);
            let grip = if direction > 0.0 {
                before.right_bottom() - vec2(6.0, 6.0)
            } else {
                before.left_top() + vec2(6.0, 6.0)
            };
            let drag = vec2(40.0, 30.0) * direction;
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![egui::Event::PointerMoved(grip)]);
            frame(vec![button(grip, true)]);
            frame(vec![egui::Event::PointerMoved(grip + drag)]);
            frame(vec![button(grip + drag, false)]);
            let after = frame(vec![]);
            assert!(
                (after.size() - before.size() - drag.abs()).length() < 2.0,
                "anchor {anchor:?}, before {before:?}, after {after:?}"
            );
            assert!(saved.is_some());
        }
    }

    #[test]
    fn preview_source_truncates_cleanly() {
        assert_eq!(preview_source("短句。", 10), "短句。");
        assert_eq!(preview_source("一二三四五六", 4), "一二三四…");
    }
}
