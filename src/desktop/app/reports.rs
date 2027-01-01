//! Book reports and quotes.

use super::*;

impl YeduApp {
    pub fn export_book_report_png(&mut self, cx: &mut Context<Self>) {
        let Some(analysis) = self.full_analysis.clone() else {
            return;
        };
        let title = analysis
            .report
            .title
            .clone()
            .or_else(|| self.store.open_book.as_ref().map(|b| b.title.clone()))
            .unwrap_or_else(|| "Untitled book".to_owned());
        self.close_all_popups();
        let theme = if self.theme().dark {
            THEMES[0]
        } else {
            THEMES[3]
        };
        self.report_dialog = Some(ReportDialog {
            analysis,
            title,
            theme,
            personal: false,
            general_data: ReportState::Idle,
            personal_data: ReportState::Idle,
            preview: None,
            cancel: Arc::default(),
        });
        self.push_modal(ActiveModal::BookReport);
        self.refresh_report_preview(cx);
    }

    pub fn refresh_report_preview(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.report_dialog else {
            return;
        };
        dialog.preview = None;
        cx.notify();
        let epoch = self.modal_epoch;
        let theme = dialog.theme;
        let personal = dialog.personal;
        if let Some(data) = dialog.data().cloned() {
            cx.spawn(async move |this, cx| {
                let preview = cx
                    .background_executor()
                    .spawn(async move {
                        rgba_to_render_image(book_report_export::render(&data, theme, 1))
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if let Some(dialog) = &mut app.report_dialog
                        && app.modal_epoch == epoch
                        && dialog.personal == personal
                        && dialog.theme == theme
                    {
                        dialog.preview = Some(preview);
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        // Segmentation is independent of the selected palette. Prepare each
        // edition only once, including when switching while a job is pending.
        if !matches!(dialog.state(), ReportState::Idle) {
            return;
        }
        if personal {
            dialog.personal_data = ReportState::Preparing;
        } else {
            dialog.general_data = ReportState::Preparing;
        }
        let analysis = dialog.analysis.clone();
        let title = dialog.title.clone();
        let cancel = dialog.cancel.clone();
        let settings = &self.store.settings;
        let reader = personal.then(|| {
            let lang = analysis.book.lang;
            let style_offset = if settings.writing_style && lang.is_zh() {
                analysis.style_score.map_or(0., |score| {
                    hanstat::style::target_offset(score, settings.style_weight)
                })
            } else {
                0.
            };
            Personal {
                cpm: settings.effective_cpm_of(lang, rs::measured_now_of(lang)),
                style_offset,
                status_counts: analysis.overview.status_counts,
            }
        });
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { BookReportData::prepare(&analysis, title, reader, &cancel) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.active_modal != Some(ActiveModal::BookReport) || epoch != app.modal_epoch {
                    return;
                }
                let Some(dialog) = &mut app.report_dialog else {
                    return;
                };
                let state = match result {
                    Ok(data) => ReportState::Ready(Arc::new(data)),
                    Err(e) => ReportState::Failed(e),
                };
                if personal {
                    dialog.personal_data = state;
                } else {
                    dialog.general_data = state;
                }
                if dialog.personal == personal {
                    app.refresh_report_preview(cx);
                }
            });
        })
        .detach();
    }

    pub fn save_book_report_png(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.report_dialog.as_ref().filter(|d| d.preview.is_some()) else {
            return;
        };
        let Some(data) = dialog.data().cloned() else {
            return;
        };
        let theme = dialog.theme;
        let mode = if dialog.personal {
            "personal"
        } else {
            "general"
        };
        let default_name = format!("{}-{mode}.png", data.title);
        cx.spawn(async move |this, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PNG Image", &["png"])
                .save_file()
                .await
            else {
                return;
            };
            let path = handle.path().to_path_buf();
            let disp = path.display().to_string();
            let result = cx
                .background_executor()
                .spawn(async move {
                    book_report_export::render(&data, theme, book_report_export::PRINT_SCALE)
                        .save_with_format(path, image::ImageFormat::Png)
                })
                .await;
            let _ = this.update(cx, |app, cx| match result {
                Ok(()) => app.push_toast(format!("Saved {mode} report to {disp}"), cx),
                Err(e) => app.push_toast(format!("PNG save failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn open_quote_modal(
        &mut self,
        quote: String,
        book_title: String,
        chapter_label: String,
        cx: &mut Context<Self>,
    ) {
        self.close_all_popups();
        self.quote_text = quote;
        self.quote_book_title = book_title.clone();
        self.quote_chapter_label = chapter_label;
        self.quote_title_input
            .update(cx, |i, _| i.value = book_title);
        let open = self.store.open_book.as_ref().map(|o| o.id.as_str());
        let author = open.map_or("", |id| self.store.author(id)).to_owned();
        self.quote_author_input.update(cx, |i, _| i.value = author);
        let today = hanstat::reading_stats::local_now()
            .strftime("%Y-%m-%d")
            .to_string();
        self.quote_date_input.update(cx, |i, _| i.value = today);
        self.quote_theme_id = if let Some(ref qp) = self.reader_prefs.quote_prefs {
            self.quote_aspect = match qp.ratio.as_str() {
                "square" => crate::quote_export::QuoteAspect::Square,
                "horizontal" => crate::quote_export::QuoteAspect::Horizontal,
                _ => crate::quote_export::QuoteAspect::Vertical,
            };
            self.quote_direction_follow = qp.direction == "follow";
            self.quote_vertical = if self.quote_direction_follow {
                self.reader_layout == ReaderLayoutMode::Vertical
            } else {
                qp.direction == "vertical"
            };
            self.quote_font_name = qp.quote_font.clone();
            self.quote_title_font_name = qp.title_font.clone();
            self.quote_show_chapter = qp.show_chapter;
            self.quote_show_date = qp.show_date;
            self.quote_show_seal = qp.show_seal;
            if qp.theme == "follow" || qp.theme.is_empty() {
                self.reader_theme_id.clone()
            } else {
                qp.theme.clone()
            }
        } else {
            self.quote_direction_follow = true;
            self.quote_vertical = self.reader_layout == ReaderLayoutMode::Vertical;
            self.reader_theme_id.clone()
        };
        self.quote_overflow = false;
        self.quote_preview = None;
        self.quote_preview_key.clear();
        self.push_modal(ActiveModal::QuoteCard);
        cx.notify();
    }

    pub fn save_quote_prefs(&mut self) {
        let ratio = match self.quote_aspect {
            crate::quote_export::QuoteAspect::Square => "square",
            crate::quote_export::QuoteAspect::Horizontal => "horizontal",
            crate::quote_export::QuoteAspect::Vertical => "portrait",
        }
        .to_owned();
        let direction = if self.quote_direction_follow {
            "follow"
        } else if self.quote_vertical {
            "vertical"
        } else {
            "horizontal"
        }
        .to_owned();
        self.reader_prefs.quote_prefs = Some(crate::reader_state::SavedQuotePrefs {
            theme: if self.quote_theme_id == self.reader_theme_id {
                "follow".to_owned()
            } else {
                self.quote_theme_id.clone()
            },
            direction,
            ratio,
            style: "classic".to_owned(),
            quote_font: self.quote_font_name.clone(),
            title_font: self.quote_title_font_name.clone(),
            show_author: (self.reader_prefs.quote_prefs.as_ref()).and_then(|q| q.show_author),
            show_chapter: self.quote_show_chapter,
            show_date: self.quote_show_date,
            show_seal: self.quote_show_seal,
        });
        self.save_reader_prefs();
    }

    pub(super) fn resolve_quote_font_path(
        &self,
        family_name: Option<&str>,
    ) -> Option<std::path::PathBuf> {
        let name = family_name?.trim();
        if name.is_empty() {
            return None;
        }
        self.reader_fonts
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
            .and_then(|f| f.paths.first().cloned())
    }

    pub fn quote_options(&self, cx: &Context<Self>) -> QuoteOptions {
        let vertical = if self.quote_direction_follow {
            self.reader_layout == ReaderLayoutMode::Vertical
        } else {
            self.quote_vertical
        };
        let quote_font_path = self.resolve_quote_font_path(self.quote_font_name.as_deref());
        let title_font_path = match self.quote_title_font_name.as_deref() {
            Some(hanstat_sync::lan::QUOTE_TITLE_SAME) => quote_font_path.clone(),
            other => self.resolve_quote_font_path(other),
        };
        QuoteOptions {
            vertical,
            author: self.quote_author_input.read(cx).value.trim().to_owned(),
            date: self.quote_date_input.read(cx).value.trim().to_owned(),
            use_sans: self.quote_use_sans,
            quote_font_path,
            title_font_path,
            show_chapter: self.quote_show_chapter,
            show_date: self.quote_show_date,
            show_seal: self.quote_show_seal,
        }
    }

    pub fn copy_quote_card_to_clipboard(&mut self, cx: &mut Context<Self>) {
        let rth = crate::theme::resolve_reader_theme(&self.quote_theme_id, &self.custom_themes);
        let opts = self.quote_options(cx);
        let quote_text = self.quote_text.clone();
        let book_title = self.quote_book_title.clone();
        let ch_label = self.quote_chapter_label.clone();
        let aspect = self.quote_aspect;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::quote_export::encode_quote_card_png_bytes(
                        &quote_text,
                        &book_title,
                        &ch_label,
                        aspect,
                        &opts,
                        &rth,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(png_bytes) => {
                    let img = gpui::Image::from_bytes(gpui::ImageFormat::Png, png_bytes);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&img));
                    app.push_toast("Copied quote card image to clipboard", cx);
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn save_quote_card_dialog(&mut self, cx: &mut Context<Self>) {
        let default_name = format!("{}-quote.png", self.quote_book_title);
        let rth = crate::theme::resolve_reader_theme(&self.quote_theme_id, &self.custom_themes);
        let opts = self.quote_options(cx);
        let quote_text = self.quote_text.clone();
        let book_title = self.quote_book_title.clone();
        let ch_label = self.quote_chapter_label.clone();
        let aspect = self.quote_aspect;
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PNG Image", &["png"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let disp = path.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    save_quote_card_png(
                        &path,
                        &quote_text,
                        &book_title,
                        &ch_label,
                        aspect,
                        &opts,
                        &rth,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved quote card to {disp}"), cx),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }
}
