//! Floating pixel mascot overlay for GPUI: loads all 11 day/night sprite
//! sheets from `assets/mascot/`, renders crisp 2× nearest-neighbour frames with
//! gentle idle sway, night fireflies (囊萤夜读), and a Catppuccin speech bubble
//! when clicked.

use crate::motion;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    AnimationExt, CursorStyle, Div, FontWeight, MouseButton, MouseDownEvent, ObjectFit,
    RenderImage, Window, div, img, prelude::*, px,
};
use hanstat::settings::{MascotDesign, Settings};
use image::{Frame, RgbaImage};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const FRAME_W: u32 = 70;
const FRAME_H: u32 = 78;
const FRAMES: usize = 12;
const SCALE: u32 = 2;

const GOAL_MET_OPUS: &[u8] = include_bytes!("../../assets/goal-met.opus");

macro_rules! day_lines {
    ($prefix:literal) => {
        &[
            (
                "加油！",
                include_bytes!(concat!($prefix, "01.opus")) as &[u8],
            ),
            (
                "你真棒！",
                include_bytes!(concat!($prefix, "02.opus")) as &[u8],
            ),
            (
                "再读一页吧！",
                include_bytes!(concat!($prefix, "03.opus")) as &[u8],
            ),
            (
                "坚持就是胜利！",
                include_bytes!(concat!($prefix, "04.opus")) as &[u8],
            ),
            (
                "慢慢来，别着急。",
                include_bytes!(concat!($prefix, "05.opus")) as &[u8],
            ),
            (
                "今天也要加油哦！",
                include_bytes!(concat!($prefix, "06.opus")) as &[u8],
            ),
            (
                "你比昨天更厉害了！",
                include_bytes!(concat!($prefix, "07.opus")) as &[u8],
            ),
            (
                "我相信你！",
                include_bytes!(concat!($prefix, "08.opus")) as &[u8],
            ),
            (
                "别放弃，你可以的！",
                include_bytes!(concat!($prefix, "09.opus")) as &[u8],
            ),
            (
                "你越来越厉害了！",
                include_bytes!(concat!($prefix, "10.opus")) as &[u8],
            ),
            (
                "每天进步一点点！",
                include_bytes!(concat!($prefix, "11.opus")) as &[u8],
            ),
            (
                "认真读书的你最好看！",
                include_bytes!(concat!($prefix, "12.opus")) as &[u8],
            ),
            (
                "累了就休息一下吧。",
                include_bytes!(concat!($prefix, "13.opus")) as &[u8],
            ),
            (
                "不认识的字，慢慢学。",
                include_bytes!(concat!($prefix, "14.opus")) as &[u8],
            ),
            (
                "哇，太厉害了吧！",
                include_bytes!(concat!($prefix, "15.opus")) as &[u8],
            ),
            (
                "有我陪着你呢。",
                include_bytes!(concat!($prefix, "16.opus")) as &[u8],
            ),
            (
                "我们一起读书吧！",
                include_bytes!(concat!($prefix, "17.opus")) as &[u8],
            ),
            (
                "好样的，继续！",
                include_bytes!(concat!($prefix, "18.opus")) as &[u8],
            ),
            (
                "千里之行，始于足下。",
                include_bytes!(concat!($prefix, "19.opus")) as &[u8],
            ),
            (
                "熟能生巧，加油哦！",
                include_bytes!(concat!($prefix, "20.opus")) as &[u8],
            ),
            (
                "天天就是天天！",
                include_bytes!(concat!($prefix, "21.opus")) as &[u8],
            ),
        ]
    };
}

macro_rules! night_lines {
    ($prefix:literal) => {
        &[
            (
                "今晚夜色真美，正好读书。",
                include_bytes!(concat!($prefix, "22.opus")) as &[u8],
            ),
            (
                "萤火虫来陪你读书了！",
                include_bytes!(concat!($prefix, "23.opus")) as &[u8],
            ),
            (
                "借着萤火，再读一章吧。",
                include_bytes!(concat!($prefix, "24.opus")) as &[u8],
            ),
            (
                "夜里读书，别有一番滋味。",
                include_bytes!(concat!($prefix, "25.opus")) as &[u8],
            ),
            (
                "别读太晚，早点休息哦。",
                include_bytes!(concat!($prefix, "26.opus")) as &[u8],
            ),
        ]
    };
}

static MALE_DAY: &[(&str, &[u8])] = day_lines!("../../assets/mascot/line-");
static MALE_NIGHT: &[(&str, &[u8])] = night_lines!("../../assets/mascot/line-");
static FEMALE_DAY: &[(&str, &[u8])] = day_lines!("../../assets/mascot/female/line-");
static FEMALE_NIGHT: &[(&str, &[u8])] = night_lines!("../../assets/mascot/female/line-");
static WANGLIN_LINES: &[(&str, &[u8])] = &[
    (
        "顺为凡，逆则仙，只在心中一念间。",
        include_bytes!("../../assets/mascot/wanglin/line-01.opus"),
    ),
    (
        "我辈修士，何惜一战！",
        include_bytes!("../../assets/mascot/wanglin/line-02.opus"),
    ),
    (
        "不要动，我带你去杀人。",
        include_bytes!("../../assets/mascot/wanglin/line-03.opus"),
    ),
    (
        "三息内，还留在此地者，斩！",
        include_bytes!("../../assets/mascot/wanglin/line-04.opus"),
    ),
    (
        "求的是一颗逆心，修的是一根逆骨！",
        include_bytes!("../../assets/mascot/wanglin/line-05.opus"),
    ),
];

/// Drop-in compatible custom mascot line stored in `mascot-lines.json` + `mascot-lines/<id>.opus`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomMascotLine {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub voice: String,
    #[serde(default)]
    pub voice_label: String,
    #[serde(default)]
    pub secs: f64,
    #[serde(default)]
    pub mascots: Vec<MascotDesign>,
}

impl CustomMascotLine {
    pub fn clip_path(&self) -> PathBuf {
        hanstat::models::app_dir()
            .join("mascot-lines")
            .join(format!("{}.opus", self.id))
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct CustomLinesFile {
    lines: Vec<CustomMascotLine>,
    last_voice: Option<String>,
}

fn custom_lines_path() -> PathBuf {
    hanstat::models::app_dir().join("mascot-lines.json")
}

pub fn load_custom_lines() -> Vec<CustomMascotLine> {
    hanstat::saver::load_json::<CustomLinesFile>(&custom_lines_path())
        .map(|f| f.lines)
        .unwrap_or_default()
}

pub fn save_custom_lines(lines: &[CustomMascotLine]) -> Result<(), String> {
    let mut file: CustomLinesFile =
        hanstat::saver::load_json(&custom_lines_path()).unwrap_or_default();
    file.lines = lines.to_vec();
    hanstat::saver::write(
        &custom_lines_path(),
        serde_json::to_vec_pretty(&file).unwrap_or_default(),
    )
}

pub fn add_custom_line_blocking(
    text: String,
    synthesize: bool,
    tts_cfg: &crate::tts_engine::TtsConfig,
) -> Result<CustomMascotLine, String> {
    let text = text.trim().to_owned();
    if text.is_empty() {
        return Err("Enter a line for the mascot first.".to_owned());
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let id = format!(
        "{:016x}",
        hanstat::dict::xxh64::xxh64(format!("{nanos}:{text}").as_bytes(), 0)
    );
    let mut voice = "silent".to_owned();
    let mut voice_label = "Text bubble only".to_owned();
    let mut secs = 0.0_f64;

    if synthesize {
        let pcm_res: Result<(Vec<i16>, String, String), String> = match tts_cfg.source {
            crate::tts_engine::TtsSource::Azure => {
                if let Ok(Some(key)) = hanstat::tts_core::key::load() {
                    let v = tts_cfg.active_azure_voice().to_owned();
                    let mp3 = hanstat::tts_core::azure::Azure::new(&tts_cfg.region, &key)
                        .synth(&text, &v, 0)
                        .map_err(|e| e.to_string())?;
                    let (f32s, rate) = crate::tts_engine::decode_mp3_mono(mp3)?;
                    let resampled = if rate == hanstat::tts_core::opus::RATE {
                        f32s
                    } else {
                        hanstat::tts_core::audio::resample(
                            &f32s,
                            rate,
                            hanstat::tts_core::opus::RATE,
                        )
                    };
                    let i16s: Vec<i16> = resampled
                        .iter()
                        .map(|x| (x * 32767.0).round().clamp(-32768.0, 32767.0) as i16)
                        .collect();
                    Ok((i16s, format!("azure:{v}"), format!("Azure ({v})")))
                } else {
                    Err("No Azure key saved".to_owned())
                }
            }
            crate::tts_engine::TtsSource::Local => {
                let ls = hanstat::tts_core::local::LocalSettings {
                    speaker: tts_cfg.local_speaker.clone(),
                    designed: tts_cfg.local_designed.clone(),
                    instruct: tts_cfg.local_instruct.clone(),
                    temperature: tts_cfg.local_temperature,
                    top_k: tts_cfg.local_top_k,
                    top_p: tts_cfg.local_top_p,
                    repetition_penalty: tts_cfg.local_repetition_penalty,
                    chunk_chars: tts_cfg.local_chunk_chars,
                    parallel: tts_cfg.local_parallel,
                    ..hanstat::tts_core::local::LocalSettings::default()
                };
                let pcm = hanstat::tts_core::local::preview(&text, &ls)?;
                let v = if let Some(d) = &tts_cfg.local_designed {
                    format!("designed:{d}")
                } else {
                    format!("speaker:{}", tts_cfg.local_speaker)
                };
                Ok((
                    pcm,
                    v,
                    format!("Local ({})", tts_cfg.active_local_voice_name()),
                ))
            }
        };

        if let Ok((pcm, v_id, v_lbl)) = pcm_res
            && !pcm.is_empty()
        {
            secs = pcm.len() as f64 / f64::from(hanstat::tts_core::opus::RATE);
            let ogg = hanstat::tts_core::opus::encode(&pcm)?;
            let dir = hanstat::models::app_dir().join("mascot-lines");
            let _ = std::fs::create_dir_all(&dir);
            hanstat::saver::write(&dir.join(format!("{id}.opus")), ogg)?;
            voice = v_id;
            voice_label = v_lbl;
        }
    }

    let line = CustomMascotLine {
        id,
        text,
        voice,
        voice_label,
        secs,
        mascots: MascotDesign::ALL.to_vec(),
    };
    let mut lines = load_custom_lines();
    lines.insert(0, line.clone());
    save_custom_lines(&lines)?;
    Ok(line)
}

pub fn delete_custom_line(id: &str) -> Result<(), String> {
    let mut lines = load_custom_lines();
    if let Some(pos) = lines.iter().position(|l| l.id == id) {
        let removed = lines.remove(pos);
        let _ = std::fs::remove_file(removed.clip_path());
        save_custom_lines(&lines)?;
    }
    Ok(())
}

/// Decode and play an Ogg Opus clip asynchronously on a detached thread,
/// cancelling any previously playing mascot voice clip first so lines never overlap.
pub fn play_opus_bytes_bg(bytes: Vec<u8>) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ACTIVE_STOP: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();
    let slot = ACTIVE_STOP.get_or_init(|| Mutex::new(None));
    let my_stop = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = slot.lock() {
        if let Some(prev) = guard.take() {
            prev.store(true, Ordering::Relaxed);
        }
        *guard = Some(my_stop.clone());
    }
    std::thread::spawn(move || {
        if my_stop.load(Ordering::Relaxed) {
            return;
        }
        if let Ok((samples, rate)) = hanstat::tts_core::opus::decode(bytes) {
            if my_stop.load(Ordering::Relaxed) {
                return;
            }
            let _ = crate::tts_engine::play_f32_samples_cancellable(&samples, rate, &my_stop);
        }
    });
}

/// Play the bundled goal-met celebratory chime (`assets/goal-met.opus`).
pub fn play_goal_met_chime() {
    play_opus_bytes_bg(GOAL_MET_OPUS.to_vec());
}

fn sheet_bytes(design: MascotDesign, night: bool) -> &'static [u8] {
    match (design, night) {
        (MascotDesign::Design1, false) => include_bytes!("../../assets/mascot/sheet.png"),
        (MascotDesign::Design1, true) => include_bytes!("../../assets/mascot/night.png"),
        (MascotDesign::Design2, false) => include_bytes!("../../assets/mascot/konghou-day.png"),
        (MascotDesign::Design2, true) => include_bytes!("../../assets/mascot/konghou-night.png"),
        (MascotDesign::Design3, false) => include_bytes!("../../assets/mascot/jian-day.png"),
        (MascotDesign::Design3, true) => include_bytes!("../../assets/mascot/jian-night.png"),
        (MascotDesign::Design4, false) => include_bytes!("../../assets/mascot/fan-day.png"),
        (MascotDesign::Design4, true) => include_bytes!("../../assets/mascot/fan-night.png"),
        (MascotDesign::Design5, false) => include_bytes!("../../assets/mascot/spear-day.png"),
        (MascotDesign::Design5, true) => include_bytes!("../../assets/mascot/spear-night.png"),
        (MascotDesign::Design6, false) => include_bytes!("../../assets/mascot/guqin-day.png"),
        (MascotDesign::Design6, true) => include_bytes!("../../assets/mascot/guqin-night.png"),
        (MascotDesign::Design7, false) => include_bytes!("../../assets/mascot/archer-day.png"),
        (MascotDesign::Design7, true) => include_bytes!("../../assets/mascot/archer-night.png"),
        (MascotDesign::Design8, false) => {
            include_bytes!("../../assets/mascot/wanglin-classic-day.png")
        }
        (MascotDesign::Design8, true) => {
            include_bytes!("../../assets/mascot/wanglin-classic-night.png")
        }
        (MascotDesign::Design9, false) => {
            include_bytes!("../../assets/mascot/wanglin-ascendant-day.png")
        }
        (MascotDesign::Design9, true) => {
            include_bytes!("../../assets/mascot/wanglin-ascendant-night.png")
        }
        (MascotDesign::Design10, false) => {
            include_bytes!("../../assets/mascot/wanglin-demon-day.png")
        }
        (MascotDesign::Design10, true) => {
            include_bytes!("../../assets/mascot/wanglin-demon-night.png")
        }
        (MascotDesign::Design11, false) => {
            include_bytes!("../../assets/mascot/wanglin-purple-day.png")
        }
        (MascotDesign::Design11, true) => {
            include_bytes!("../../assets/mascot/wanglin-purple-night.png")
        }
    }
}

pub fn is_night_now(s: &Settings) -> bool {
    let now = jiff::Zoned::now();
    let mins = (now.hour() as u16) * 60 + (now.minute() as u16);
    let start = s.mascot_night;
    let end = s.mascot_night_end;
    if start == end {
        true
    } else if start < end {
        mins >= start && mins < end
    } else {
        mins >= start || mins < end
    }
}

/// Cached 2× nearest-neighbour frame-0 preview sprite for the Settings Mascot picker.
pub fn preview_image(design: MascotDesign, night: bool) -> Option<Arc<RenderImage>> {
    type PreviewCache = Mutex<HashMap<(u8, bool), Arc<RenderImage>>>;
    static CACHE: OnceLock<PreviewCache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (design as u8, night);
    if let Ok(g) = cache.lock()
        && let Some(img) = g.get(&key)
    {
        return Some(img.clone());
    }
    let decoded = image::load_from_memory(sheet_bytes(design, night)).ok()?;
    let sheet = decoded.to_rgba8();
    let sw = FRAME_W.min(sheet.width());
    let sh = FRAME_H.min(sheet.height());
    let mut scaled = RgbaImage::new(sw * SCALE, sh * SCALE);
    for y in 0..sh {
        for x in 0..sw {
            let p = *sheet.get_pixel(x, y);
            let bgra = image::Rgba([p[2], p[1], p[0], p[3]]);
            for dy in 0..SCALE {
                for dx in 0..SCALE {
                    scaled.put_pixel(x * SCALE + dx, y * SCALE + dy, bgra);
                }
            }
        }
    }
    let render_img = Arc::new(RenderImage::new(vec![Frame::new(scaled)]));
    if let Ok(mut g) = cache.lock() {
        g.insert(key, render_img.clone());
    }
    Some(render_img)
}

pub struct MascotState {
    loaded_key: Option<(MascotDesign, bool)>,
    idle_frames: Vec<Arc<RenderImage>>,
    blink_frames: Vec<Arc<RenderImage>>,
    talk_frames: Vec<Arc<RenderImage>>,
    cheer_frames: Vec<Arc<RenderImage>>,
    flute_frames: Vec<Arc<RenderImage>>,
    pub frame: usize,
    tick_count: usize,
    pub bubble: Option<(String, Instant)>,
    pub cheer_until: Option<Instant>,
    line_cursor: usize,
}

impl MascotState {
    pub fn new() -> Self {
        Self {
            loaded_key: None,
            idle_frames: Vec::new(),
            blink_frames: Vec::new(),
            talk_frames: Vec::new(),
            cheer_frames: Vec::new(),
            flute_frames: Vec::new(),
            frame: 0,
            tick_count: 0,
            bubble: None,
            cheer_until: None,
            line_cursor: 0,
        }
    }

    pub fn ensure_loaded(&mut self, settings: &Settings) {
        let key = (settings.mascot_design, is_night_now(settings));
        if self.loaded_key == Some(key) {
            return;
        }
        self.loaded_key = Some(key);
        let bytes = sheet_bytes(key.0, key.1);
        let Ok(decoded) = image::load_from_memory(bytes) else {
            self.idle_frames.clear();
            self.blink_frames.clear();
            self.talk_frames.clear();
            self.cheer_frames.clear();
            self.flute_frames.clear();
            return;
        };
        let sheet = decoded.to_rgba8();
        // Sheet layout: Row 0 = Idle, Row 1 = Blink, Rows 2..=4 = Talk,
        // Rows 5..=7 = Cheer, Row 8 = Flute.
        self.idle_frames = slice_row(&sheet, 0);
        self.blink_frames = slice_row(&sheet, 1);
        let mut talk = Vec::new();
        for r in 2..=4 {
            talk.extend(slice_row(&sheet, r));
        }
        self.talk_frames = if talk.is_empty() {
            self.idle_frames.clone()
        } else {
            talk
        };
        let mut cheer = Vec::new();
        for r in 5..=7 {
            cheer.extend(slice_row(&sheet, r));
        }
        self.cheer_frames = if cheer.is_empty() {
            self.talk_frames.clone()
        } else {
            cheer
        };
        self.flute_frames = slice_row(&sheet, 8);
    }

    pub fn tick(&mut self) {
        self.frame = (self.frame + 1) % (FRAMES * 3);
        self.tick_count = self.tick_count.wrapping_add(1);
        let now = Instant::now();
        if let Some((_, until)) = &self.bubble
            && now >= *until
        {
            self.bubble = None;
        }
        if let Some(until) = self.cheer_until
            && now >= until
        {
            self.cheer_until = None;
        }
    }

    pub fn trigger_cheer(&mut self, text: String) {
        let until = Instant::now() + Duration::from_secs(6);
        self.cheer_until = Some(until);
        self.bubble = Some((text, until));
    }

    pub fn on_click_for(&mut self, settings: &Settings, custom_lines: &[CustomMascotLine]) {
        let design = settings.mascot_design;
        let night = is_night_now(settings);
        let female = matches!(
            design,
            MascotDesign::Design2 | MascotDesign::Design6 | MascotDesign::Design7
        );
        let wanglin = matches!(
            design,
            MascotDesign::Design8
                | MascotDesign::Design9
                | MascotDesign::Design10
                | MascotDesign::Design11
        );

        let mut pool: Vec<(String, Option<Vec<u8>>)> = Vec::new();
        for cl in custom_lines {
            if cl.mascots.is_empty() || cl.mascots.contains(&design) {
                let clip = std::fs::read(cl.clip_path()).ok();
                pool.push((cl.text.clone(), clip));
            }
        }
        let (day_src, night_src) = if female {
            (FEMALE_DAY, FEMALE_NIGHT)
        } else {
            (MALE_DAY, MALE_NIGHT)
        };
        if night {
            for &(t, b) in night_src {
                pool.push((t.to_owned(), Some(b.to_vec())));
            }
        }
        if wanglin {
            for &(t, b) in WANGLIN_LINES {
                pool.push((t.to_owned(), Some(b.to_vec())));
            }
        }
        for &(t, b) in day_src {
            pool.push((t.to_owned(), Some(b.to_vec())));
        }

        if pool.is_empty() {
            return;
        }
        let idx = self.line_cursor % pool.len();
        self.line_cursor = self.line_cursor.wrapping_add(1);
        let (text, audio) = &pool[idx];
        if let Some(bytes) = audio {
            play_opus_bytes_bg(bytes.clone());
        }
        self.bubble = Some((text.clone(), Instant::now() + Duration::from_secs(4)));
    }

    pub fn current_image(&self) -> Option<Arc<RenderImage>> {
        let cheering = self.cheer_until.is_some_and(|u| Instant::now() < u);
        let talking = self.bubble.is_some();
        let row = if cheering && !self.cheer_frames.is_empty() {
            &self.cheer_frames
        } else if talking && !self.talk_frames.is_empty() {
            &self.talk_frames
        } else if !self.flute_frames.is_empty() && (self.tick_count % 720) >= 672 {
            // Periodic flute flourish when resting quietly
            &self.flute_frames
        } else if !self.blink_frames.is_empty() && (self.tick_count % 60) < FRAMES {
            // Periodic natural blink cycle
            &self.blink_frames
        } else {
            &self.idle_frames
        };
        if row.is_empty() {
            None
        } else {
            Some(row[self.frame % row.len()].clone())
        }
    }
}

fn slice_row(sheet: &RgbaImage, row: u32) -> Vec<Arc<RenderImage>> {
    let mut out = Vec::with_capacity(FRAMES);
    let y0 = row * FRAME_H;
    if y0 + FRAME_H > sheet.height() {
        return out;
    }
    let out_w = FRAME_W * SCALE;
    let out_h = FRAME_H * SCALE;

    for f in 0..(FRAMES as u32) {
        let x0 = f * FRAME_W;
        if x0 + FRAME_W > sheet.width() {
            break;
        }
        let mut buf = RgbaImage::new(out_w, out_h);
        for y in 0..FRAME_H {
            for x in 0..FRAME_W {
                let mut p = *sheet.get_pixel(x0 + x, y0 + y);
                // GPUI RenderImage expects BGRA pixel order
                p.0.swap(0, 2);
                for dy in 0..SCALE {
                    for dx in 0..SCALE {
                        buf.put_pixel(x * SCALE + dx, y * SCALE + dy, p);
                    }
                }
            }
        }
        out.push(Arc::new(RenderImage::new(vec![Frame::new(buf)])));
    }
    out
}

/// Render the floating mascot (draggable to any position, persisted to `settings.mascot_pos`).
#[allow(clippy::too_many_arguments)]
pub fn render_mascot_overlay(
    mascot: &mut MascotState,
    settings: &Settings,
    in_reader: bool,
    reduce_motion: bool,
    window: &Window,
    th: &YeduTheme,
    on_down: impl Fn(
        &mut crate::app::YeduApp,
        &MouseDownEvent,
        &mut Window,
        &mut gpui::Context<crate::app::YeduApp>,
    ) + 'static,
    cx: &mut gpui::Context<crate::app::YeduApp>,
) -> Option<Div> {
    let cheering = mascot.cheer_until.is_some_and(|u| Instant::now() < u);
    if !settings.mascot || (in_reader && !settings.mascot_in_reader && !cheering) {
        return None;
    }
    mascot.ensure_loaded(settings);
    let image = mascot.current_image()?;
    let night = is_night_now(settings);
    let bubble = mascot
        .bubble
        .as_ref()
        .filter(|(_, until)| Instant::now() < *until)
        .map(|(text, _)| text.clone());

    let sprite_w = (FRAME_W * SCALE) as f32 * 0.72;
    let sprite_h = (FRAME_H * SCALE) as f32 * 0.72;

    let vp = window.viewport_size();
    let vp_w: f32 = vp.width.into();
    let vp_h: f32 = vp.height.into();
    let pad_x = 18.0_f32;
    let top_min = 52.0_f32;
    let bottom_pad = 36.0_f32;
    let room_x = (vp_w - sprite_w - pad_x * 2.0).max(0.0);
    let room_y = (vp_h - sprite_h - top_min - bottom_pad).max(0.0);
    let [fx, fy] = settings.mascot_pos.unwrap_or([1.0, 1.0]);
    let left_px = pad_x + fx.clamp(0.0, 1.0) * room_x;
    let top_px = top_min + fy.clamp(0.0, 1.0) * room_y;
    let bubble_left = fx > 0.5;

    let mut container = div()
        .absolute()
        .left(px(left_px))
        .top(px(top_px))
        .w(px(sprite_w))
        .h(px(sprite_h));

    if let Some(text) = bubble {
        let mut b = div()
            .absolute()
            .bottom(px(sprite_h + 8.0))
            .w(px(230.0))
            .px(px(13.0))
            .py(px(9.0))
            .rounded(px(12.0))
            .bg(th.popover_bg)
            .border_1()
            .border_color(with_alpha(th.mauve, 0.48))
            .shadow(th.popover_shadow())
            .text_size(px(12.5))
            .line_height(px(18.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(th.text)
            .child(text);
        if bubble_left {
            b = b.right(px(0.0));
        } else {
            b = b.left(px(0.0));
        }
        container = container.child(b.with_animation(
            "mascot-bubble",
            motion::snappy(reduce_motion),
            |el, t| el.opacity(t),
        ));
    }

    let mut sprite_box = div()
        .id("yedu-mascot-sprite")
        .relative()
        .w(px(sprite_w))
        .h(px(sprite_h))
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.mt(px(-2.0)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev, win, cx| {
                on_down(this, ev, win, cx);
            }),
        )
        .child(
            img(image)
                .w(px(sprite_w))
                .h(px(sprite_h))
                .object_fit(ObjectFit::Contain),
        );

    // Subtle animated firefly glints around the night mascot (囊萤夜读)
    if night {
        let phase = (mascot.frame as f32 / FRAMES as f32) * std::f32::consts::TAU;
        let f1_y = 14.0 + phase.sin() * 5.0;
        let f2_y = 32.0 + (phase + 2.1).cos() * 6.0;
        sprite_box = sprite_box
            .child(
                div()
                    .absolute()
                    .left(px(8.0))
                    .top(px(f1_y))
                    .w(px(5.0))
                    .h(px(5.0))
                    .rounded_full()
                    .bg(with_alpha(th.yellow, 0.88)),
            )
            .child(
                div()
                    .absolute()
                    .right(px(6.0))
                    .top(px(f2_y))
                    .w(px(4.0))
                    .h(px(4.0))
                    .rounded_full()
                    .bg(with_alpha(th.peach, 0.78)),
            );
    }

    Some(container.child(sprite_box))
}
