//! Reader sentence and selection translation via the shared local LLM
//! (`Qwen3.5-4B` on `llama-server`, [`hanstat::llm`]).
//!
//! Right-clicking a sentence (or selection) in the reader opens a floating
//! translation card anchored beside the highlighted text. Translations stream
//! from a background thread, reuse any already-running `llama-server` (such as
//! one started by the writing-style rater), respect VRAM limits alongside the
//! local TTS voice, and cache results in memory for the session.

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
        click_pos,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    text: String,
    context: Option<String>,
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
        let dl_size = llm::download_size();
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
        let ctx_bg = ctx.clone();

        let initial_phase = if download_first {
            Phase::Downloading {
                done: 0,
                total: llm::download_size().max(1),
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
                    let res = llm::download(&|done, total| {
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
                let res =
                    llm::translate_stream(&target, context.as_deref(), &cancel_bg, |ev| match ev {
                        TranslateEvent::Starting => send(Msg::Starting),
                        TranslateEvent::Ready(info) => send(Msg::Ready(info)),
                        TranslateEvent::Delta(piece) => send(Msg::Delta(piece)),
                    });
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

    /// Draw the floating translation card. Returns `Some("…")` for a brief status toast if desired.
    pub fn ui(&mut self, ctx: &egui::Context, popup_theme_id: &str, base_size: f32, now: f64) {
        if self.active.is_none() {
            return;
        }
        let th: &'static Theme = if popup_theme_id == popup::SAME_AS_PAGES {
            theme::get(ctx)
        } else {
            &theme::THEMES[theme::index(popup_theme_id)]
        };
        let screen = crate::palette::popup_bounds(ctx);
        let size = (base_size * 0.82).clamp(13.0, 17.0);
        let width = (size * 26.0).clamp(280.0, (screen.width() - 24.0).max(240.0));
        let inner_w = (width - 24.0).max(160.0);

        // Anchor below the highlighted sentence (or click point), flipping above near the bottom.
        let anchor = self.anchor.unwrap_or_else(|| {
            let p = self.active.as_ref().unwrap().req.click_pos;
            Rect::from_center_size(p, vec2(4.0, 4.0))
        });
        let below = screen.bottom() - anchor.bottom() >= 200.0
            || anchor.top() - screen.top() < screen.bottom() - anchor.bottom();
        let (pos, pivot) = if below {
            (
                pos2(
                    anchor.left().clamp(
                        screen.left() + 8.0,
                        (screen.right() - width - 8.0).max(screen.left() + 8.0),
                    ),
                    (anchor.bottom() + 8.0).min(screen.bottom() - 40.0),
                ),
                egui::Align2::LEFT_TOP,
            )
        } else {
            (
                pos2(
                    anchor.left().clamp(
                        screen.left() + 8.0,
                        (screen.right() - width - 8.0).max(screen.left() + 8.0),
                    ),
                    (anchor.top() - 8.0).max(screen.top() + 40.0),
                ),
                egui::Align2::LEFT_BOTTOM,
            )
        };

        let mut close_clicked = false;
        let mut download_clicked = false;
        let mut retry_clicked = false;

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
                egui::Frame::new()
                    .fill(bg)
                    .stroke(egui::Stroke::new(1.0, border))
                    .corner_radius(8)
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 4],
                        blur: 18,
                        spread: 0,
                        color: Color32::from_black_alpha(if th.dark { 90 } else { 40 }),
                    })
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(inner_w);

                        // Header: title + optional CPU note + Copy & Close buttons.
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Translation")
                                    .size(size * 0.85)
                                    .strong()
                                    .color(th.subtle),
                            );
                            if let Some(note) = cpu_badge(&active.phase) {
                                ui.label(
                                    RichText::new(note)
                                        .size(size * 0.78)
                                        .color(th.muted),
                                );
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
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
                                                    RichText::new(lbl)
                                                        .size(size * 0.82)
                                                        .color(if copied { th.accent } else { th.subtle }),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            ctx.copy_text(copyable.to_owned());
                                            active.copied_until = now + 1.5;
                                        }
                                    }
                                },
                            );
                        });

                        ui.add_space(4.0);
                        // Compact muted source line so it's clear what is translated.
                        let src_preview = preview_source(&active.req.text, 120);
                        ui.label(
                            RichText::new(src_preview)
                                .size(size * 0.85)
                                .color(th.muted),
                        );
                        ui.add_space(4.0);
                        ui.separator();
                        ui.add_space(4.0);

                        match &active.phase {
                            Phase::NeedsDownload { size: bytes } => {
                                ui.label(
                                    RichText::new(
                                        "Local translation uses Qwen3.5-4B (shared with writing-style ratings). Download once to translate offline?",
                                    )
                                    .size(size * 0.92)
                                    .color(th.text),
                                );
                                ui.add_space(8.0);
                                let gb = *bytes as f64 / 1e9;
                                if ui
                                    .button(icons::text(
                                        ctx,
                                        icons::DOWNLOAD,
                                        &format!("Download ({gb:.1} GB)"),
                                        size * 0.9,
                                    ))
                                    .clicked()
                                {
                                    download_clicked = true;
                                }
                            }
                            Phase::Downloading { done, total } => {
                                let t = (*total).max(1);
                                ui.label(
                                    RichText::new("Downloading Qwen3.5-4B…")
                                        .size(size * 0.92)
                                        .color(th.text),
                                );
                                ui.add_space(4.0);
                                ui.add(
                                    egui::ProgressBar::new(*done as f32 / t as f32)
                                        .desired_width(inner_w)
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
                            Phase::Translating { text, .. } => {
                                if text.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(
                                            RichText::new("Translating…")
                                                .size(size * 0.95)
                                                .color(th.subtle),
                                        );
                                    });
                                } else {
                                    egui::ScrollArea::vertical()
                                        .id_salt("reader-translate-scroll")
                                        .max_height((screen.height() * 0.4).max(120.0))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(text).size(size).color(th.text),
                                            );
                                        });
                                }
                            }
                            Phase::Done { text, .. } => {
                                egui::ScrollArea::vertical()
                                    .id_salt("reader-translate-scroll")
                                    .max_height((screen.height() * 0.4).max(120.0))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(text).size(size).color(th.text),
                                        );
                                    });
                            }
                            Phase::Failed(err) => {
                                ui.label(
                                    RichText::new(err)
                                        .size(size * 0.9)
                                        .color(th.red),
                                );
                                ui.add_space(6.0);
                                if ui.button("Retry").clicked() {
                                    retry_clicked = true;
                                }
                            }
                        }
                    });
            });
        active.rect = Some(area.response.rect);

        if close_clicked {
            self.close();
        } else if download_clicked {
            let req = self.active.as_ref().unwrap().req.clone();
            self.launch_worker(req, true, ctx);
        } else if retry_clicked {
            let req = self.active.as_ref().unwrap().req.clone();
            let dl = llm::download_size() > 0;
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
    fn preview_source_truncates_cleanly() {
        assert_eq!(preview_source("短句。", 10), "短句。");
        assert_eq!(preview_source("一二三四五六", 4), "一二三四…");
    }
}
