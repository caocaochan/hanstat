//! Translating sentences.

use super::*;

impl YeduApp {
    pub fn dismiss_reader_translation(&mut self) {
        if let Some(tr) = self.reader_translation.take() {
            tr.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn translate_reader_sentence(
        &mut self,
        text: String,
        context: Option<String>,
        lang: Lang,
        anchor: Option<gpui::Point<gpui::Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let trimmed = text.trim_matches('　').trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        self.dismiss_reader_translation();
        self.reader_translation_seq = self.reader_translation_seq.wrapping_add(1);
        let id = self.reader_translation_seq;

        let dl_size = hanstat::llm::Task::Translation.download_size();
        if dl_size > 0 {
            self.reader_translation = Some(ReaderTranslation {
                id,
                source: trimmed,
                translated: String::new(),
                status: "Model required".to_owned(),
                loading: false,
                is_error: false,
                needs_download: Some(dl_size),
                lang,
                context,
                anchor,
                cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            });
            cx.notify();
            return;
        }

        self.launch_reader_translation(id, trimmed, context, lang, anchor, false, cx);
    }

    pub fn download_and_translate_reader(&mut self, cx: &mut Context<Self>) {
        let Some(cur) = self.reader_translation.clone() else {
            return;
        };
        self.dismiss_reader_translation();
        self.reader_translation_seq = self.reader_translation_seq.wrapping_add(1);
        let id = self.reader_translation_seq;
        self.launch_reader_translation(id, cur.source, cur.context, cur.lang, cur.anchor, true, cx);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn launch_reader_translation(
        &mut self,
        id: u64,
        source: String,
        context: Option<String>,
        lang: Lang,
        anchor: Option<gpui::Point<gpui::Pixels>>,
        download_first: bool,
        cx: &mut Context<Self>,
    ) {
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.reader_translation = Some(ReaderTranslation {
            id,
            source: source.clone(),
            translated: String::new(),
            status: if download_first {
                "Downloading Hy-MT3…".to_owned()
            } else {
                "Starting Hy-MT3…".to_owned()
            },
            loading: true,
            is_error: false,
            needs_download: None,
            lang,
            context: context.clone(),
            anchor,
            cancel: cancel.clone(),
        });
        cx.notify();

        enum TrMsg {
            Download(u64, u64),
            Starting,
            Ready(String),
            Delta(String),
            Done(String),
            Error(String),
        }

        let Some(target_lang_name) = self.reader_prefs.translation_target.resolve_for(lang) else {
            let msg = if self.reader_prefs.translation_target
                == hanstat::llm::TranslationTarget::Off
            {
                "Inline translation is turned off in Settings › Reader.".to_owned()
            } else {
                format!(
                    "Choose a different translation target language in Settings › Reader to translate {} text.",
                    lang.name()
                )
            };
            self.reader_translation = Some(ReaderTranslation {
                id,
                source,
                translated: msg,
                status: String::new(),
                loading: false,
                is_error: true,
                needs_download: None,
                lang,
                context,
                anchor,
                cancel,
            });
            cx.notify();
            return;
        };

        let (tx, rx) = std::sync::mpsc::channel::<TrMsg>();
        let cancel_bg = cancel.clone();
        let _ = std::thread::Builder::new()
            .name("gpui-reader-translate".into())
            .spawn(move || {
                if download_first {
                    if let Err(e) = hanstat::llm::Task::Translation.download(&|done, total| {
                        let _ = tx.send(TrMsg::Download(done, total));
                    }) {
                        let _ = tx.send(TrMsg::Error(format!("Download failed: {e}")));
                        return;
                    }
                    if cancel_bg.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                }
                let res = hanstat::llm::translate_stream_with_target(
                    &source,
                    context.as_deref(),
                    lang,
                    target_lang_name,
                    &cancel_bg,
                    |ev| match ev {
                        hanstat::llm::TranslateEvent::Starting => {
                            let _ = tx.send(TrMsg::Starting);
                        }
                        hanstat::llm::TranslateEvent::Ready(info) => {
                            let label = match info.placement {
                                Some(p) if !p.trim().is_empty() => format!("Hy-MT3 · {p}"),
                                _ => match info.mode {
                                    hanstat::llm::Mode::Cpu => "Hy-MT3 · CPU".to_owned(),
                                    _ => "Hy-MT3 · GPU".to_owned(),
                                },
                            };
                            let _ = tx.send(TrMsg::Ready(label));
                        }
                        hanstat::llm::TranslateEvent::Delta(piece) => {
                            let _ = tx.send(TrMsg::Delta(piece));
                        }
                    },
                );
                if cancel_bg.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                match res {
                    Ok((full, _)) => {
                        let _ = tx.send(TrMsg::Done(full.trim().to_owned()));
                    }
                    Err(e) if !e.is_empty() => {
                        let _ = tx.send(TrMsg::Error(e));
                    }
                    Err(_) => {}
                }
            });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(24))
                    .await;
                let mut batch = Vec::new();
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(m) => batch.push(m),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if !batch.is_empty() || disconnected {
                    let keep_going = this
                        .update(cx, |app, cx| {
                            let Some(tr) = app.reader_translation.as_mut() else {
                                return false;
                            };
                            if tr.id != id {
                                return false;
                            }
                            let mut finished = false;
                            for msg in batch {
                                match msg {
                                    TrMsg::Download(done, total) => {
                                        let pct = if total > 0 {
                                            ((done as f64 / total as f64) * 100.0).round() as u64
                                        } else {
                                            0
                                        };
                                        tr.status = format!("Downloading Hy-MT3… {pct}%");
                                    }
                                    TrMsg::Starting => {
                                        tr.status = "Loading Hy-MT3 model…".to_owned();
                                    }
                                    TrMsg::Ready(label) => {
                                        tr.status = label;
                                    }
                                    TrMsg::Delta(piece) => {
                                        tr.translated.push_str(&piece);
                                    }
                                    TrMsg::Done(full) => {
                                        if !full.is_empty() {
                                            tr.translated = full;
                                        }
                                        tr.loading = false;
                                        finished = true;
                                    }
                                    TrMsg::Error(e) => {
                                        tr.translated = e;
                                        tr.status = "Translation error".to_owned();
                                        tr.loading = false;
                                        tr.is_error = true;
                                        finished = true;
                                    }
                                }
                            }
                            if disconnected && tr.loading {
                                tr.loading = false;
                                finished = true;
                            }
                            cx.notify();
                            !finished && !disconnected
                        })
                        .unwrap_or(false);
                    if !keep_going {
                        break;
                    }
                }
            }
        })
        .detach();
    }
}
