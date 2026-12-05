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
    Expired,
    Review,
    Conflict,
    Transfer { started: f64 },
    Interrupted,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Standard,
    Conflict,
    Interrupted,
}

#[derive(Clone, Copy)]
enum PositionChoice {
    Desktop,
    Phone,
    Both,
}

const BOOKS: [&str; 3] = ["雾渡", "紙上花園", "겨울 바다"];
const READING_POSITIONS: usize = 2;
const DATA: [(&str, bool); 7] = [
    ("Book files", true),
    ("Shelf metadata", true),
    ("Reading positions", true),
    ("Reading direction", false),
    ("Typography and spacing", false),
    ("Active reader theme", false),
    ("Per-book language and encoding", true),
];

#[derive(Clone, Copy)]
struct Dialog {
    phase: Phase,
    scenario: Scenario,
    books: [bool; BOOKS.len()],
    data: [bool; DATA.len()],
    position: Option<PositionChoice>,
}

impl Default for Dialog {
    fn default() -> Self {
        Self {
            phase: Phase::Scan,
            scenario: Scenario::Standard,
            books: [true; BOOKS.len()],
            data: [true, true, true, true, true, false, true],
            position: None,
        }
    }
}

impl Dialog {
    fn selected_data(&self) -> impl Iterator<Item = &'static str> + '_ {
        let has_books = self.books.contains(&true);
        DATA.into_iter()
            .zip(self.data)
            .filter(move |((_, per_book), selected)| *selected && (has_books || !per_book))
            .map(|((label, _), _)| label)
    }

    fn syncs_books(&self) -> bool {
        self.books.contains(&true)
            && DATA
                .into_iter()
                .zip(self.data)
                .any(|((_, per_book), selected)| per_book && selected)
    }
}

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("HANSTAT_ANDROID_SYNC_PREVIEW").is_some())
}

pub(crate) fn open(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(Id::unique(WINDOW_ID), Dialog::default()));
}

pub(crate) fn show(ctx: &egui::Context) {
    if !enabled() {
        return;
    }
    let id = Id::unique(WINDOW_ID);
    let Some(mut dialog) = ctx.data(|data| data.get_temp::<Dialog>(id)) else {
        return;
    };
    let mut close = false;
    let now = ctx.input(|input| input.time);
    let response = egui::Modal::new(id).show(ctx, |ui| {
        ui.set_width(345.0);
        ui.heading("Sync with Android");
        ui.weak("Pairing preview");
        ui.add_space(12.0);
        match dialog.phase {
            Phase::Scan => {
                ui.label("Open Sync with desktop in 夜读 on your phone, then scan this code.");
                ui.add_space(8.0);
                ui.vertical_centered(draw_qr);
                ui.add_space(8.0);
                if ui.button("Use sample handset").clicked() {
                    dialog.scenario = Scenario::Standard;
                    dialog.phase = Phase::Review;
                }
                ui.collapsing("Other preview scenarios", |ui| {
                    if ui.button("Expired QR code").clicked() {
                        dialog.phase = Phase::Expired;
                    }
                    for (label, scenario) in [
                        ("Conflicting reading positions", Scenario::Conflict),
                        ("Interrupted transfer", Scenario::Interrupted),
                    ] {
                        if ui.button(label).clicked() {
                            dialog.scenario = scenario;
                            dialog.phase = Phase::Review;
                        }
                    }
                });
            }
            Phase::Expired => {
                ui.strong("QR code expired");
                ui.label("Display a new code and scan it on your phone.");
                if ui.button("Show a new code").clicked() {
                    dialog.phase = Phase::Scan;
                }
            }
            Phase::Review => {
                ui.strong("Pixel 8 Pro");
                ui.label("Books to sync");
                for (title, checked) in BOOKS.into_iter().zip(&mut dialog.books) {
                    ui.checkbox(checked, title);
                }
                ui.add_space(6.0);
                ui.label("What to sync");
                for ((label, _), checked) in DATA.into_iter().zip(&mut dialog.data) {
                    ui.checkbox(checked, label);
                }
                let can_sync = dialog.selected_data().next().is_some();
                if ui
                    .add_enabled(can_sync, egui::Button::new("Confirm sync"))
                    .clicked()
                {
                    dialog.position = None;
                    let position_conflict = dialog.scenario == Scenario::Conflict
                        && dialog.books[0]
                        && dialog.data[READING_POSITIONS];
                    dialog.phase = if position_conflict {
                        Phase::Conflict
                    } else {
                        Phase::Transfer { started: now }
                    };
                }
            }
            Phase::Conflict => {
                ui.strong("Choose a reading position");
                ui.label(BOOKS[0]);
                for (label, chapter, choice) in [
                    (
                        "Use desktop position",
                        "第三章 · 河灯",
                        PositionChoice::Desktop,
                    ),
                    (
                        "Use phone position",
                        "第二章 · 雾里的人",
                        PositionChoice::Phone,
                    ),
                    (
                        "Keep both for now",
                        "Review the passages later",
                        PositionChoice::Both,
                    ),
                ] {
                    ui.label(chapter);
                    if ui.button(label).clicked() {
                        dialog.position = Some(choice);
                        dialog.phase = Phase::Transfer { started: now };
                    }
                }
                if ui.button("Back to review").clicked() {
                    dialog.phase = Phase::Review;
                }
            }
            Phase::Transfer { started } => {
                ui.label("Syncing with Pixel 8 Pro…");
                let progress = ((now - started) / 1.8).clamp(0.0, 1.0) as f32;
                ui.add(egui::ProgressBar::new(progress).show_percentage());
                if dialog.scenario == Scenario::Interrupted && progress >= 0.6 {
                    dialog.phase = Phase::Interrupted;
                } else if progress >= 1.0 {
                    dialog.phase = Phase::Done;
                } else {
                    ctx.request_repaint_after_secs(0.08);
                }
                if ui.button("Cancel transfer").clicked() {
                    dialog.phase = Phase::Review;
                }
            }
            Phase::Interrupted => {
                ui.strong("Connection lost");
                ui.label("Reconnect the phone to the same network to retry.");
                if ui.button("Retry").clicked() {
                    dialog.scenario = Scenario::Standard;
                    dialog.phase = Phase::Transfer { started: now };
                }
            }
            Phase::Done => {
                ui.strong("Sync complete");
                ui.label("Sample transfer with Pixel 8 Pro");
                if dialog.syncs_books() {
                    for (title, checked) in BOOKS.into_iter().zip(dialog.books) {
                        if checked {
                            ui.label(title);
                        }
                    }
                }
                for label in dialog.selected_data() {
                    ui.label(label);
                }
                if let Some(position) = dialog.position {
                    ui.weak(match position {
                        PositionChoice::Desktop => "Kept the desktop reading position.",
                        PositionChoice::Phone => "Kept the phone reading position.",
                        PositionChoice::Both => "Both sample positions are available to review.",
                    });
                }
            }
        }
        ui.add_space(6.0);
        close = ui
            .button(if matches!(dialog.phase, Phase::Done) {
                "Done"
            } else {
                "Cancel"
            })
            .clicked();
    });
    let close = close || response.should_close();
    ctx.data_mut(|data| {
        if close {
            data.remove::<Dialog>(id);
        } else {
            data.insert_temp(id, dialog);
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
