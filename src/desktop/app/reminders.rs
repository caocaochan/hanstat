//! Break reminders on desktop: icon rendering/caching, ticking the shared
//! clock, and showing reminders through the mascot or silent toast.

use super::*;
use hanstat_reading_core::reminders::{self, Kind, Reminder, ReminderCat};
use image::{Rgba, RgbaImage};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

const GINGER_EYES: &[u8] = include_bytes!("../../../assets/mascot/rest/ginger/eyes.png");
const GINGER_POSTURE: &[u8] = include_bytes!("../../../assets/mascot/rest/ginger/posture.png");
const GINGER_WATER: &[u8] = include_bytes!("../../../assets/mascot/rest/ginger/water.png");

const TUXEDO_EYES: &[u8] = include_bytes!("../../../assets/mascot/rest/tuxedo/eyes.png");
const TUXEDO_POSTURE: &[u8] = include_bytes!("../../../assets/mascot/rest/tuxedo/posture.png");
const TUXEDO_WATER: &[u8] = include_bytes!("../../../assets/mascot/rest/tuxedo/water.png");

const CALICO_EYES: &[u8] = include_bytes!("../../../assets/mascot/rest/calico/eyes.png");
const CALICO_POSTURE: &[u8] = include_bytes!("../../../assets/mascot/rest/calico/posture.png");
const CALICO_WATER: &[u8] = include_bytes!("../../../assets/mascot/rest/calico/water.png");

fn icon_png_bytes(cat: ReminderCat, kind: Kind) -> &'static [u8] {
    match (cat, kind) {
        (ReminderCat::Ginger, Kind::Eyes) => GINGER_EYES,
        (ReminderCat::Ginger, Kind::Posture) => GINGER_POSTURE,
        (ReminderCat::Ginger, Kind::Water) => GINGER_WATER,
        (ReminderCat::Tuxedo, Kind::Eyes) => TUXEDO_EYES,
        (ReminderCat::Tuxedo, Kind::Posture) => TUXEDO_POSTURE,
        (ReminderCat::Tuxedo, Kind::Water) => TUXEDO_WATER,
        (ReminderCat::Calico, Kind::Eyes) => CALICO_EYES,
        (ReminderCat::Calico, Kind::Posture) => CALICO_POSTURE,
        (ReminderCat::Calico, Kind::Water) => CALICO_WATER,
    }
}

/// Alpha-aware premultiplied Lanczos3 downsample so transparent borders never
/// bleed dark fringes into anti-aliased edges.
fn downsample_premultiplied(src: &RgbaImage, target: u32) -> RgbaImage {
    let target = target.max(1);
    let (w, h) = src.dimensions();
    let mut premul = RgbaImage::new(w, h);
    for (x, y, px) in src.enumerate_pixels() {
        let a = px[3] as f32 / 255.0;
        premul.put_pixel(
            x,
            y,
            Rgba([
                (px[0] as f32 * a).round() as u8,
                (px[1] as f32 * a).round() as u8,
                (px[2] as f32 * a).round() as u8,
                px[3],
            ]),
        );
    }
    let resized = image::imageops::resize(
        &premul,
        target,
        target,
        image::imageops::FilterType::Lanczos3,
    );
    let mut out = RgbaImage::new(target, target);
    for (x, y, px) in resized.enumerate_pixels() {
        let a = px[3];
        if a == 0 {
            out.put_pixel(x, y, Rgba([0, 0, 0, 0]));
        } else {
            let af = a as f32 / 255.0;
            out.put_pixel(
                x,
                y,
                Rgba([
                    ((px[0] as f32 / af).round()).clamp(0.0, 255.0) as u8,
                    ((px[1] as f32 / af).round()).clamp(0.0, 255.0) as u8,
                    ((px[2] as f32 / af).round()).clamp(0.0, 255.0) as u8,
                    a,
                ]),
            );
        }
    }
    out
}

/// Composite a thin light silhouette rim behind the downsampled cat icon for
/// dark surfaces so dark coats (especially Tuxedo) remain clearly legible.
fn apply_dark_rim(img: &RgbaImage, dpr: f32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let radius = (dpr.max(1.0) * 1.35).round().clamp(1.0, 4.0) as i32;
    let r2 = (radius * radius) as f32 + 0.5;
    let mut out = RgbaImage::new(w, h);
    let rim_rgb = [244.0_f32, 241.0_f32, 236.0_f32];

    for y in 0..h {
        for x in 0..w {
            let fg = img.get_pixel(x, y);
            let fg_a = fg[3] as f32 / 255.0;
            if fg_a >= 0.995 {
                out.put_pixel(x, y, *fg);
                continue;
            }
            let mut max_a = 0.0_f32;
            let y0 = (y as i32 - radius).max(0);
            let y1 = (y as i32 + radius).min(h as i32 - 1);
            let x0 = (x as i32 - radius).max(0);
            let x1 = (x as i32 + radius).min(w as i32 - 1);
            for ny in y0..=y1 {
                let dy = (ny - y as i32) as f32;
                for nx in x0..=x1 {
                    let dx = (nx - x as i32) as f32;
                    if dx * dx + dy * dy <= r2 {
                        let a = img.get_pixel(nx as u32, ny as u32)[3] as f32 / 255.0;
                        if a > max_a {
                            max_a = a;
                        }
                    }
                }
            }
            let rim_a = (max_a * 0.54).clamp(0.0, 1.0);
            let out_a = fg_a + rim_a * (1.0 - fg_a);
            if out_a <= 0.001 {
                out.put_pixel(x, y, Rgba([0, 0, 0, 0]));
            } else {
                let mut ch = [0u8; 4];
                for i in 0..3 {
                    let c = (fg[i] as f32 * fg_a + rim_rgb[i] * rim_a * (1.0 - fg_a)) / out_a;
                    ch[i] = c.round().clamp(0.0, 255.0) as u8;
                }
                ch[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
                out.put_pixel(x, y, Rgba(ch));
            }
        }
    }
    out
}

type IconKey = (ReminderCat, Kind, u32, bool);

static ICON_CACHE: LazyLock<Mutex<HashMap<IconKey, Arc<RenderImage>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Downsampled, cached reminder cat icon for the target logical size, display
/// scale factor and surface theme (`dark` adds a thin light silhouette rim).
pub fn reminder_icon_image(
    cat: ReminderCat,
    kind: Kind,
    logical_px: f32,
    dpr: f32,
    dark: bool,
) -> Option<Arc<RenderImage>> {
    let dpr = if dpr.is_finite() && dpr > 0.0 {
        dpr
    } else {
        1.0
    };
    let phys_px = (logical_px * dpr).round().clamp(16.0, 256.0) as u32;
    let key = (cat, kind, phys_px, dark);
    if let Ok(cache) = ICON_CACHE.lock()
        && let Some(img) = cache.get(&key)
    {
        return Some(img.clone());
    }
    let decoded = image::load_from_memory(icon_png_bytes(cat, kind))
        .ok()?
        .to_rgba8();
    let down = downsample_premultiplied(&decoded, phys_px);
    let final_img = if dark {
        apply_dark_rim(&down, dpr)
    } else {
        down
    };
    let rendered = rgba_to_render_image(final_img);
    if let Ok(mut cache) = ICON_CACHE.lock() {
        cache.insert(key, rendered.clone());
    }
    Some(rendered)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_millis() as u64
}

macro_rules! reminder_voice_clips {
    ($prefix:literal) => {
        [
            include_bytes!(concat!(
                "../../../assets/mascot/rest/",
                $prefix,
                "-eyes-1.opus"
            )),
            include_bytes!(concat!(
                "../../../assets/mascot/rest/",
                $prefix,
                "-eyes-2.opus"
            )),
            include_bytes!(concat!(
                "../../../assets/mascot/rest/",
                $prefix,
                "-eyes-3.opus"
            )),
            include_bytes!(concat!(
                "../../../assets/mascot/rest/",
                $prefix,
                "-posture-1.opus"
            )),
            include_bytes!(concat!(
                "../../../assets/mascot/rest/",
                $prefix,
                "-posture-2.opus"
            )),
            include_bytes!(concat!(
                "../../../assets/mascot/rest/",
                $prefix,
                "-posture-3.opus"
            )),
            include_bytes!(concat!(
                "../../../assets/mascot/rest/",
                $prefix,
                "-water-1.opus"
            )),
            include_bytes!(concat!(
                "../../../assets/mascot/rest/",
                $prefix,
                "-water-2.opus"
            )),
            include_bytes!(concat!(
                "../../../assets/mascot/rest/",
                $prefix,
                "-water-3.opus"
            )),
        ]
    };
}

const ZH_MALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("zh-male");
const ZH_FEMALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("zh-female");
const JA_MALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("ja-male");
const JA_FEMALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("ja-female");
const KO_MALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("ko-male");
const KO_FEMALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("ko-female");
const EN_MALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("en-male");
const EN_FEMALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("en-female");
const ES_MALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("es-male");
const ES_FEMALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("es-female");
const DE_MALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("de-male");
const DE_FEMALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("de-female");
const FR_MALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("fr-male");
const FR_FEMALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("fr-female");
const ID_MALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("id-male");
const ID_FEMALE_CLIPS: [&[u8]; 9] = reminder_voice_clips!("id-female");

/// Embedded Opus voice clip for the given mascot design, reminder kind and line.
pub fn reminder_clip_bytes(design: u8, kind: Kind, line: usize) -> &'static [u8] {
    use hanstat_reading_core::lang::Lang;
    use hanstat_reading_core::mascot as core_mascot;

    let voice = match (
        core_mascot::design_lang(design),
        core_mascot::is_female(design),
    ) {
        (Lang::Zh, false) => &ZH_MALE_CLIPS,
        (Lang::Zh, true) => &ZH_FEMALE_CLIPS,
        (Lang::Ja, false) => &JA_MALE_CLIPS,
        (Lang::Ja, true) => &JA_FEMALE_CLIPS,
        (Lang::Ko, false) => &KO_MALE_CLIPS,
        (Lang::Ko, true) => &KO_FEMALE_CLIPS,
        (Lang::En, false) => &EN_MALE_CLIPS,
        (Lang::En, true) => &EN_FEMALE_CLIPS,
        (Lang::Es, false) => &ES_MALE_CLIPS,
        (Lang::Es, true) => &ES_FEMALE_CLIPS,
        (Lang::De, false) => &DE_MALE_CLIPS,
        (Lang::De, true) => &DE_FEMALE_CLIPS,
        (Lang::Fr, false) => &FR_MALE_CLIPS,
        (Lang::Fr, true) => &FR_FEMALE_CLIPS,
        (Lang::Id, false) => &ID_MALE_CLIPS,
        (Lang::Id, true) => &ID_FEMALE_CLIPS,
    };
    let idx = kind.index() * reminders::LINES_PER_KIND + (line % reminders::LINES_PER_KIND);
    voice[idx]
}

impl YeduApp {
    /// Ticked once a second after the reading timer and comic clock have ticked.
    pub fn tick_break_reminders(
        &mut self,
        reader_counted: bool,
        reader_taken_back_ms: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        let settings = rs::with(|st| st.settings.reminder_settings());
        let ms = now_ms();
        let prev_ms = self.reminder_last_ms.replace(ms);
        let dt_ms = prev_ms.map_or(0, |p| ms.saturating_sub(p));

        let in_front = self.history_foreground.unwrap_or(true);
        let comic_counted = self.comic_clock.last_counted();
        let comic_taken_back_ms = self.comic_clock.last_taken_back_ms();
        let tts_playing = self.reader_tts_playing;

        let reading = in_front && (reader_counted || comic_counted || tts_playing);
        let listened_ms = if !in_front && tts_playing {
            dt_ms.min(reminders::MAX_TICK_MS)
        } else {
            0
        };
        let taken_back_ms = reader_taken_back_ms.saturating_add(comic_taken_back_ms);

        let now_inst = Instant::now();
        let mascot_busy = {
            let st = &self.mascot_view.read(cx).state;
            st.is_dragging() || st.is_speaking()
        };
        let celebrating = self.goal_celebrate_until.is_some_and(|u| now_inst < u);
        let toast_active = self.toast.as_ref().is_some_and(|t| now_inst < t.until);
        let free = in_front
            && self.is_reading()
            && self.reader_peek_return.is_none()
            && self.active_modal.is_none()
            && self.open_menu.is_none()
            && !self.reader_contents_open
            && !self.reader_aa_open
            && !self.reader_search_open
            && !self.reader_stats_open
            && !self.reader_tts_open
            && !self.vn_backlog_open
            && self.tts_picker.is_none()
            && self.active_lookup.is_none()
            && self.popup_children.is_empty()
            && self.reader_translation.is_none()
            && self.reader_context_menu.is_none()
            && !self.comic_menu_open()
            && !self
                .reader_selection
                .as_ref()
                .is_some_and(|s| !s.text.is_empty())
            && self.mascot_drag.is_none()
            && !mascot_busy
            && !celebrating
            && !toast_active;

        let due = self.reminder_clock.tick(
            reminders::Now {
                ms,
                reading,
                listened_ms,
                taken_back_ms,
                free,
            },
            &settings,
        );
        if let Some(reminder) = due {
            self.show_break_reminder(reminder, settings.aloud, cx);
            return true;
        }
        false
    }

    pub fn trigger_reminder_preview(&mut self, cx: &mut Context<Self>) {
        let reminder = self.reminder_clock.preview();
        let aloud = rs::with(|st| st.settings.remind_aloud);
        self.show_break_reminder(reminder, aloud, cx);
    }

    pub fn show_break_reminder(&mut self, reminder: Reminder, aloud: bool, cx: &mut Context<Self>) {
        if self.store.settings.mascot {
            let design = self.store.settings.mascot_design.number();
            let text = reminders::line_text(design, reminder.kind, reminder.line).to_owned();
            let clip_bytes = if aloud {
                Some(reminder_clip_bytes(design, reminder.kind, reminder.line).to_vec())
            } else {
                None
            };
            let (secs, voice) = if let Some(bytes) = clip_bytes {
                let s = crate::mascot::clip_secs(&bytes).clamp(0.4, 8.0);
                let v = crate::mascot::play_opus_bytes_voice(bytes);
                self.pause_read_aloud_for_mascot(s);
                (s, Some(v))
            } else {
                (0.0, None)
            };
            let settings = self.store.settings.clone();
            self.mascot_view.update(cx, |mv, cx| {
                mv.state
                    .trigger_reminder(reminder.kind, text, secs, voice, &settings);
                cx.notify();
            });
        } else {
            let text = reminders::plain_text(reminder.kind);
            self.push_toast_for(text, reminders::DISPLAY_SECS, Some(reminder.kind), cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_144_embedded_reminder_clips_decode_and_have_valid_duration() {
        let mut seen = HashSet::new();
        for design in 1..=hanstat_reading_core::mascot::DESIGNS {
            for kind in Kind::ALL {
                for line in 0..reminders::LINES_PER_KIND {
                    let clip = reminders::clip_name(design, kind, line);
                    let bytes = reminder_clip_bytes(design, kind, line);
                    assert!(!bytes.is_empty(), "empty clip for {clip}");
                    if !seen.insert(clip.clone()) {
                        continue;
                    }
                    let (samples, rate) = hanstat::tts_core::opus::decode(bytes.to_vec())
                        .unwrap_or_else(|e| panic!("decode failed for {clip}: {e}"));
                    assert_eq!(rate, hanstat::tts_core::opus::RATE, "rate for {clip}");
                    let secs = samples.len() as f64 / rate as f64;
                    assert!(
                        (0.4..=7.5).contains(&secs),
                        "clip {clip} duration {secs:.2}s outside 0.4..=7.5s"
                    );
                    let rms = (samples.iter().map(|&s| (s as f64).powi(2)).sum::<f64>()
                        / samples.len().max(1) as f64)
                        .sqrt();
                    assert!(rms > 0.01, "clip {clip} appears silent (rms={rms:.4})");
                }
            }
        }
        assert_eq!(seen.len(), 144, "expected 16 voices × 9 lines = 144 clips");
    }

    #[test]
    fn all_9_embedded_cat_icons_decode_as_448_square_rgba() {
        for cat in ReminderCat::ALL {
            for kind in Kind::ALL {
                let img = image::load_from_memory(icon_png_bytes(cat, kind))
                    .unwrap_or_else(|e| panic!("decode {cat:?}/{kind:?}: {e}"))
                    .to_rgba8();
                assert_eq!(img.dimensions(), (448, 448), "{cat:?}/{kind:?}");
            }
        }
    }
}
