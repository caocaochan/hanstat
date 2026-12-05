//! Desktop pairing dialog exercised with a sample handset and inert QR payload.

use eframe::egui::{self, Color32, Id, Rect, Sense, pos2, vec2};
use std::sync::OnceLock;

const WINDOW_ID: &str = "android-sync-preview";

// QR version 1 for the text `yedu-preview`. The four-module quiet zone is drawn below.
const QR_ROWS: [u32; 21] = [
    0x1fd27f, 0x105641, 0x174c5d, 0x17485d, 0x175e5d, 0x104741, 0x1fd57f, 0x0, 0xbb69, 0x198e0f,
    0x16ca77, 0x13d20d, 0x12e5b, 0x182b00, 0xfde7f, 0x89541, 0x23a5d, 0x1b395d, 0x17fe5d, 0x32441,
    0xad77f,
];

#[derive(Clone, Copy)]
enum Phase {
    Scan,
    Review,
    Transfer { started: f64 },
    Done,
}

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("HANSTAT_ANDROID_SYNC_PREVIEW").is_some())
}

pub(crate) fn open(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(Id::unique(WINDOW_ID), Phase::Scan));
}

pub(crate) fn show(ctx: &egui::Context) {
    if !enabled() {
        return;
    }
    let id = Id::unique(WINDOW_ID);
    let Some(mut phase) = ctx.data(|data| data.get_temp::<Phase>(id)) else {
        return;
    };
    let mut close = false;
    let now = ctx.input(|input| input.time);
    let response = egui::Modal::new(id).show(ctx, |ui| {
        ui.set_width(345.0);
        ui.heading("Sync with Android");
        ui.weak("Pairing preview");
        ui.add_space(12.0);
        match phase {
            Phase::Scan => {
                ui.label("Open Sync with desktop in 夜读 on your phone, then scan this code.");
                ui.add_space(8.0);
                ui.vertical_centered(draw_qr);
                ui.add_space(8.0);
                if ui.button("Use sample handset").clicked() {
                    phase = Phase::Review;
                }
            }
            Phase::Review => {
                ui.strong("Pixel 8 Pro");
                ui.label("Send 3 books, reader settings, and reading positions.");
                if ui.button("Confirm sync").clicked() {
                    phase = Phase::Transfer { started: now };
                }
            }
            Phase::Transfer { started } => {
                ui.label("Sending books to Pixel 8 Pro…");
                let progress = ((now - started) / 1.8).clamp(0.0, 1.0) as f32;
                ui.add(egui::ProgressBar::new(progress).show_percentage());
                if progress >= 1.0 {
                    phase = Phase::Done;
                }
                ctx.request_repaint_after_secs(0.08);
            }
            Phase::Done => {
                ui.strong("Sync complete");
                ui.label("3 books and reader settings sent to Pixel 8 Pro in this preview.");
            }
        }
        ui.add_space(6.0);
        close = ui
            .button(if matches!(phase, Phase::Done) {
                "Done"
            } else {
                "Cancel"
            })
            .clicked();
    });
    let close = close || response.should_close();
    ctx.data_mut(|data| {
        if close {
            data.remove::<Phase>(id);
        } else {
            data.insert_temp(id, phase);
        }
    });
}

fn draw_qr(ui: &mut egui::Ui) {
    let cell = 6.0;
    let (space, _) = ui.allocate_exact_size(vec2(29.0 * cell, 29.0 * cell), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(space, 0.0, Color32::WHITE);
    for (row, bits) in QR_ROWS.into_iter().enumerate() {
        for column in 0..21 {
            if bits & (1 << column) != 0 {
                let p = pos2(
                    space.left() + (column as f32 + 4.0) * cell,
                    space.top() + (row as f32 + 4.0) * cell,
                );
                painter.rect_filled(
                    Rect::from_min_size(p, vec2(cell, cell)),
                    0.0,
                    Color32::BLACK,
                );
            }
        }
    }
}
