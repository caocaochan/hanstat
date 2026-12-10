//! Floating pixel mascot overlay for GPUI: loads all 11 day/night sprite
//! sheets from `assets/mascot/`, renders crisp 2× nearest-neighbour frames with
//! gentle idle sway, night fireflies (囊萤夜读), and a Catppuccin speech bubble
//! when clicked.

use crate::motion;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    AnimationExt, Bounds, CursorStyle, Div, FontWeight, MouseButton, ObjectFit, PathBuilder,
    Pixels, RenderImage, Window, canvas, div, img, point, prelude::*, px,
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
const PREVIEW_SCALE: u32 = 2;

/// Integer physical device pixels per source sprite pixel.
/// Always an exact integer so GPUI's linear texture sampler hits 1:1 texel
/// centers with zero smooth-scaling blur on pixel art.
pub fn physical_scale(settings: &Settings, scale_factor: f32) -> u32 {
    let step = settings.mascot_scale_clamped() as f32;
    let dpr = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    (step * dpr).round().max(1.0) as u32
}

/// Exact logical (CSS/DIP) size corresponding to integer [`physical_scale`].
pub fn sprite_logical_size(settings: &Settings, scale_factor: f32) -> (f32, f32) {
    let dpr = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let ps = physical_scale(settings, dpr);
    ((FRAME_W * ps) as f32 / dpr, (FRAME_H * ps) as f32 / dpr)
}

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
    use std::cell::Cell;
    thread_local! {
        static CACHED_MINS: Cell<Option<(Instant, u16)>> = const { Cell::new(None) };
    }
    let mins = CACHED_MINS.with(|c| {
        let now_inst = Instant::now();
        if let Some((at, m)) = c.get()
            && now_inst.duration_since(at) < Duration::from_secs(30)
        {
            return m;
        }
        let now = jiff::Zoned::now();
        let m = (now.hour() as u16) * 60 + (now.minute() as u16);
        c.set(Some((now_inst, m)));
        m
    });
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
    let mut scaled = RgbaImage::new(sw * PREVIEW_SCALE, sh * PREVIEW_SCALE);
    for y in 0..sh {
        for x in 0..sw {
            let p = *sheet.get_pixel(x, y);
            let bgra = image::Rgba([p[2], p[1], p[0], p[3]]);
            for dy in 0..PREVIEW_SCALE {
                for dx in 0..PREVIEW_SCALE {
                    scaled.put_pixel(x * PREVIEW_SCALE + dx, y * PREVIEW_SCALE + dy, bgra);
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
    loaded_key: Option<(MascotDesign, bool, u32)>,
    sheet: Option<RgbaImage>,
    idle_frames: Vec<Arc<RenderImage>>,
    blink_frames: Option<Vec<Arc<RenderImage>>>,
    talk_frames: Option<Vec<Arc<RenderImage>>>,
    cheer_frames: Option<Vec<Arc<RenderImage>>>,
    flute_frames: Option<Vec<Arc<RenderImage>>>,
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
            sheet: None,
            idle_frames: Vec::new(),
            blink_frames: None,
            talk_frames: None,
            cheer_frames: None,
            flute_frames: None,
            frame: 0,
            tick_count: 0,
            bubble: None,
            cheer_until: None,
            line_cursor: 0,
        }
    }

    fn clear_frames(&mut self, window: &mut Window) {
        self.sheet = None;
        for img in self
            .idle_frames
            .drain(..)
            .chain(self.blink_frames.take().into_iter().flatten())
            .chain(self.talk_frames.take().into_iter().flatten())
            .chain(self.cheer_frames.take().into_iter().flatten())
            .chain(self.flute_frames.take().into_iter().flatten())
        {
            let _ = window.drop_image(img);
        }
    }

    pub fn ensure_loaded(&mut self, settings: &Settings, window: &mut Window) -> bool {
        let phys_scale = physical_scale(settings, window.scale_factor());
        let night = is_night_now(settings);
        let key = (settings.mascot_design, night, phys_scale);
        if self.loaded_key == Some(key) {
            return night;
        }
        self.clear_frames(window);
        self.loaded_key = Some(key);
        let bytes = sheet_bytes(key.0, key.1);
        let Ok(decoded) = image::load_from_memory(bytes) else {
            return night;
        };
        let sheet = decoded.to_rgba8();
        // Lazy row decoding: slice only Row 0 (Idle, 12 frames) upfront so first-frame
        // mascot setup is ~9x faster; Rows 1..=8 are sliced on first animation use.
        self.idle_frames = slice_row(&sheet, 0, phys_scale);
        self.sheet = Some(sheet);
        night
    }

    fn maybe_drop_sheet(&mut self) {
        if self.blink_frames.is_some()
            && self.talk_frames.is_some()
            && self.cheer_frames.is_some()
            && self.flute_frames.is_some()
        {
            self.sheet = None;
        }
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

        enum PoolEntry<'a> {
            Custom(&'a CustomMascotLine),
            Bundled(&'static str, &'static [u8]),
        }
        let mut pool: Vec<PoolEntry<'_>> = Vec::with_capacity(48);
        for cl in custom_lines {
            if cl.mascots.is_empty() || cl.mascots.contains(&design) {
                pool.push(PoolEntry::Custom(cl));
            }
        }
        let (day_src, night_src) = if female {
            (FEMALE_DAY, FEMALE_NIGHT)
        } else {
            (MALE_DAY, MALE_NIGHT)
        };
        if night {
            for &(t, b) in night_src {
                pool.push(PoolEntry::Bundled(t, b));
            }
        }
        if wanglin {
            for &(t, b) in WANGLIN_LINES {
                pool.push(PoolEntry::Bundled(t, b));
            }
        }
        for &(t, b) in day_src {
            pool.push(PoolEntry::Bundled(t, b));
        }

        if pool.is_empty() {
            return;
        }
        let idx = self.line_cursor % pool.len();
        self.line_cursor = self.line_cursor.wrapping_add(1);
        let text = match pool[idx] {
            PoolEntry::Custom(cl) => {
                let clip_path = cl.clip_path();
                std::thread::spawn(move || {
                    if let Ok(bytes) = std::fs::read(clip_path) {
                        play_opus_bytes_bg(bytes);
                    }
                });
                cl.text.clone()
            }
            PoolEntry::Bundled(t, b) => {
                play_opus_bytes_bg(b.to_vec());
                t.to_owned()
            }
        };
        self.bubble = Some((text, Instant::now() + Duration::from_secs(4)));
    }

    pub fn current_image(&mut self) -> Option<Arc<RenderImage>> {
        let cheering = self.cheer_until.is_some_and(|u| Instant::now() < u);
        let talking = self.bubble.is_some();
        let phys_scale = self.loaded_key.map(|k| k.2).unwrap_or(1);

        let row: &[Arc<RenderImage>] = if cheering {
            if self.cheer_frames.is_none()
                && let Some(sheet) = &self.sheet
            {
                let mut cheer = Vec::new();
                for r in 5..=7 {
                    cheer.extend(slice_row(sheet, r, phys_scale));
                }
                self.cheer_frames = Some(cheer);
                self.maybe_drop_sheet();
            }
            match self.cheer_frames.as_deref() {
                Some(r) if !r.is_empty() => r,
                _ => &self.idle_frames,
            }
        } else if talking {
            if self.talk_frames.is_none()
                && let Some(sheet) = &self.sheet
            {
                let mut talk = Vec::new();
                for r in 2..=4 {
                    talk.extend(slice_row(sheet, r, phys_scale));
                }
                self.talk_frames = Some(talk);
                self.maybe_drop_sheet();
            }
            match self.talk_frames.as_deref() {
                Some(r) if !r.is_empty() => r,
                _ => &self.idle_frames,
            }
        } else if (self.tick_count % 720) >= 672 {
            // Periodic flute flourish when resting quietly
            if self.flute_frames.is_none()
                && let Some(sheet) = &self.sheet
            {
                self.flute_frames = Some(slice_row(sheet, 8, phys_scale));
                self.maybe_drop_sheet();
            }
            match self.flute_frames.as_deref() {
                Some(r) if !r.is_empty() => r,
                _ => &self.idle_frames,
            }
        } else if (self.tick_count % 60) < FRAMES {
            // Periodic natural blink cycle
            if self.blink_frames.is_none()
                && let Some(sheet) = &self.sheet
            {
                self.blink_frames = Some(slice_row(sheet, 1, phys_scale));
                self.maybe_drop_sheet();
            }
            match self.blink_frames.as_deref() {
                Some(r) if !r.is_empty() => r,
                _ => &self.idle_frames,
            }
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

fn slice_row(sheet: &RgbaImage, row: u32, scale: u32) -> Vec<Arc<RenderImage>> {
    let scale = scale.max(1) as usize;
    let mut out = Vec::with_capacity(FRAMES);
    let y0 = row * FRAME_H;
    if y0 + FRAME_H > sheet.height() {
        return out;
    }
    let fw = FRAME_W as usize;
    let fh = FRAME_H as usize;
    let out_w = fw * scale;
    let out_h = fh * scale;
    let row_bytes = out_w * 4;
    let sheet_w = sheet.width() as usize;
    let sheet_raw = sheet.as_raw();

    for f in 0..(FRAMES as u32) {
        let x0 = f * FRAME_W;
        if x0 + FRAME_W > sheet.width() {
            break;
        }
        let mut raw = vec![0u8; row_bytes * out_h];
        for y in 0..fh {
            let src_row_off = ((y0 as usize + y) * sheet_w + x0 as usize) * 4;
            let dst_first_row = y * scale * row_bytes;
            for x in 0..fw {
                let s = src_row_off + x * 4;
                // GPUI RenderImage expects BGRA pixel order
                let bgra = [
                    sheet_raw[s + 2],
                    sheet_raw[s + 1],
                    sheet_raw[s],
                    sheet_raw[s + 3],
                ];
                let d0 = dst_first_row + x * scale * 4;
                for dx in 0..scale {
                    let d = d0 + dx * 4;
                    raw[d..d + 4].copy_from_slice(&bgra);
                }
            }
            for dy in 1..scale {
                let dst_off = (y * scale + dy) * row_bytes;
                raw.copy_within(dst_first_row..dst_first_row + row_bytes, dst_off);
            }
        }
        if let Some(buf) = RgbaImage::from_raw(out_w as u32, out_h as u32, raw) {
            out.push(Arc::new(RenderImage::new(vec![Frame::new(buf)])));
        }
    }
    out
}

/// Build a single unified rounded-rectangle + curved comic speech-tail path.
/// Tracing body and tail as one closed contour guarantees zero seam between
/// the bubble body and its pointer tail.
fn build_speech_bubble_path(
    bounds: Bounds<Pixels>,
    tail_x: f32,
    tail_h: f32,
    tail_below: bool,
    tail_lean_right: bool,
    offset_y: f32,
    stroke: Option<f32>,
) -> Option<gpui::Path<Pixels>> {
    let bx: f32 = bounds.origin.x.into();
    let by: f32 = f32::from(bounds.origin.y) + offset_y;
    let bw: f32 = bounds.size.width.into();
    let bh: f32 = bounds.size.height.into();

    let inset = 1.0_f32;
    let left = bx + inset;
    let right = bx + bw - inset;
    let (top, bottom) = if tail_below {
        (by + inset, by + bh - tail_h - inset)
    } else {
        (by + tail_h + inset, by + bh - inset)
    };
    let body_w = (right - left).max(16.0);
    let body_h = (bottom - top).max(16.0);
    let r = 13.0_f32.min(body_w * 0.35).min(body_h * 0.45);

    // Tail base spans `[t_left, t_right]` on the facing edge; tip curves gently
    // toward the mascot's head like a classic comic speech bubble.
    let half_base = 8.0_f32;
    let tip_shift = if tail_lean_right { 4.5_f32 } else { -4.5_f32 };
    let t_center = (bx + tail_x).clamp(left + r + half_base + 4.0, right - r - half_base - 4.0);
    let t_left = t_center - half_base;
    let t_right = t_center + half_base;
    let tip_x = (t_center + tip_shift).clamp(left + r + 2.0, right - r - 2.0);
    // Cubic Bézier kappa for circular quarter-arcs.
    let k = r * 0.552_284_8;

    let mut pb = match stroke {
        Some(w) => PathBuilder::stroke(px(w)),
        None => PathBuilder::fill(),
    };

    // Start at top-left after corner radius and walk clockwise.
    pb.move_to(point(px(left + r), px(top)));

    if !tail_below {
        // Tail pointing UP from the top edge.
        let tip_y = by + inset;
        pb.line_to(point(px(t_left), px(top)));
        pb.curve_to(
            point(px(tip_x), px(tip_y)),
            point(px(t_left + half_base * 0.45), px(top - tail_h * 0.55)),
        );
        pb.curve_to(
            point(px(t_right), px(top)),
            point(px(t_right - half_base * 0.15), px(top - tail_h * 0.35)),
        );
    }

    // Top-right corner
    pb.line_to(point(px(right - r), px(top)));
    pb.cubic_bezier_to(
        point(px(right), px(top + r)),
        point(px(right - r + k), px(top)),
        point(px(right), px(top + r - k)),
    );

    // Right edge & bottom-right corner
    pb.line_to(point(px(right), px(bottom - r)));
    pb.cubic_bezier_to(
        point(px(right - r), px(bottom)),
        point(px(right), px(bottom - r + k)),
        point(px(right - r + k), px(bottom)),
    );

    if tail_below {
        // Tail pointing DOWN from the bottom edge (walking right-to-left).
        let tip_y = by + bh - inset;
        pb.line_to(point(px(t_right), px(bottom)));
        pb.curve_to(
            point(px(tip_x), px(tip_y)),
            point(px(t_right - half_base * 0.15), px(bottom + tail_h * 0.42)),
        );
        pb.curve_to(
            point(px(t_left), px(bottom)),
            point(px(t_left + half_base * 0.45), px(bottom + tail_h * 0.62)),
        );
    }

    // Bottom edge & bottom-left corner
    pb.line_to(point(px(left + r), px(bottom)));
    pb.cubic_bezier_to(
        point(px(left), px(bottom - r)),
        point(px(left + r - k), px(bottom)),
        point(px(left), px(bottom - r + k)),
    );

    // Left edge & top-left corner
    pb.line_to(point(px(left), px(top + r)));
    pb.cubic_bezier_to(
        point(px(left + r), px(top)),
        point(px(left), px(top + r - k)),
        point(px(left + r - k), px(top)),
    );

    pb.close();
    pb.build().ok()
}

/// Estimate snug bubble width for CJK + Latin speech text so short quips stay
/// compact while longer lines wrap comfortably.
fn estimate_bubble_width(text: &str) -> f32 {
    let mut max_line_w = 0.0_f32;
    for line in text.lines() {
        let mut w = 0.0_f32;
        for ch in line.chars() {
            w += if ch.is_ascii() {
                if ch.is_ascii_uppercase() || ch == 'W' || ch == 'M' {
                    8.2
                } else {
                    6.8
                }
            } else {
                13.2
            };
        }
        max_line_w = max_line_w.max(w);
    }
    // Horizontal padding (15px * 2) + small safety margin for shaping variance.
    (max_line_w + 36.0).clamp(92.0, 236.0)
}

/// Render the floating mascot (draggable to any position, persisted to `settings.mascot_pos`).
#[allow(clippy::too_many_arguments)]
/// Isolated GPUI view entity for the floating mascot so its 8 FPS animation tick
/// only repaints the small mascot overlay without triggering a full `YeduApp::render`.
pub struct MascotOverlayView {
    pub parent: gpui::WeakEntity<crate::app::YeduApp>,
    pub state: MascotState,
}

impl MascotOverlayView {
    pub fn new(parent: gpui::WeakEntity<crate::app::YeduApp>) -> Self {
        Self {
            parent,
            state: MascotState::new(),
        }
    }
}

impl gpui::Render for MascotOverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let Some(parent_entity) = self.parent.upgrade() else {
            return div().into_any_element();
        };
        let (settings, in_reader, mascot_above_settings, allow_modal, reduce_motion, mascot_th) = {
            let app = parent_entity.read(cx);
            let in_reader = app.route == crate::app::Route::Reader;
            let mascot_above_settings = app.active_modal == Some(crate::app::ActiveModal::Settings);
            let allow_modal = app.active_modal.is_none() || mascot_above_settings;
            let mascot_th = if in_reader && !mascot_above_settings {
                let rth =
                    crate::theme::resolve_reader_theme(&app.reader_theme_id, &app.custom_themes);
                YeduTheme::for_reader_theme(&rth, app.store.settings.text_scale())
            } else {
                app.theme()
            };
            (
                app.store.settings.clone(),
                in_reader && !mascot_above_settings,
                mascot_above_settings,
                allow_modal,
                app.reduce_motion,
                mascot_th,
            )
        };
        let _ = mascot_above_settings;
        if !allow_modal {
            return div().into_any_element();
        }
        match render_mascot_overlay_inner(
            &mut self.state,
            &settings,
            in_reader,
            reduce_motion,
            window,
            &mascot_th,
            self.parent.clone(),
        ) {
            Some(d) => d.into_any_element(),
            None => div().into_any_element(),
        }
    }
}

fn render_mascot_overlay_inner(
    mascot: &mut MascotState,
    settings: &Settings,
    in_reader: bool,
    reduce_motion: bool,
    window: &mut Window,
    th: &YeduTheme,
    parent: gpui::WeakEntity<crate::app::YeduApp>,
) -> Option<Div> {
    let cheering = mascot.cheer_until.is_some_and(|u| Instant::now() < u);
    if !settings.mascot || (in_reader && !settings.mascot_in_reader && !cheering) {
        return None;
    }
    let night = mascot.ensure_loaded(settings, window);
    let image = mascot.current_image()?;
    let bubble = mascot
        .bubble
        .as_ref()
        .filter(|(_, until)| Instant::now() < *until)
        .map(|(text, _)| text.clone());

    let dpr = window.scale_factor().max(0.5);
    let (sprite_w, sprite_h) = sprite_logical_size(settings, dpr);

    let vp = window.viewport_size();
    let vp_w: f32 = vp.width.into();
    let vp_h: f32 = vp.height.into();
    let pad_x = 18.0_f32;
    let top_min = 52.0_f32;
    let bottom_pad = 36.0_f32;
    let room_x = (vp_w - sprite_w - pad_x * 2.0).max(0.0);
    let room_y = (vp_h - sprite_h - top_min - bottom_pad).max(0.0);
    let [fx, fy] = settings.mascot_pos.unwrap_or([1.0, 1.0]);
    // Snap origin to physical device pixels so the pixel-art sprite renders
    // 1:1 on the pixel grid with zero resampling softness.
    let left_px = ((pad_x + fx.clamp(0.0, 1.0) * room_x) * dpr).round() / dpr;
    let top_px = ((top_min + fy.clamp(0.0, 1.0) * room_y) * dpr).round() / dpr;

    let mut container = div()
        .absolute()
        .left(px(left_px))
        .top(px(top_px))
        .w(px(sprite_w))
        .h(px(sprite_h));

    if let Some(text) = bubble {
        let bubble_w = estimate_bubble_width(&text);
        let tail_h = 12.0_f32;
        let place_above = top_px >= 106.0;
        let mascot_center_x = left_px + sprite_w * 0.5;

        // Center bubble over the mascot, clamped cleanly inside viewport edges.
        let ideal_left = mascot_center_x - bubble_w * 0.5;
        let clamped_left = ideal_left.clamp(12.0, (vp_w - bubble_w - 12.0).max(12.0));
        let rel_left = clamped_left - left_px;
        let tail_x = mascot_center_x - clamped_left;
        let tail_lean_right = tail_x > bubble_w * 0.5;

        let bubble_fill = th.popover_bg;
        let bubble_border = with_alpha(th.mauve, if th.dark { 0.68 } else { 0.58 });
        let bubble_shadow = with_alpha(
            gpui::hsla(0.0, 0.0, 0.0, 1.0),
            if th.dark { 0.34 } else { 0.14 },
        );

        let bubble_bg = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if let Some(shadow_path) = build_speech_bubble_path(
                    bounds,
                    tail_x,
                    tail_h,
                    place_above,
                    tail_lean_right,
                    3.0,
                    None,
                ) {
                    window.paint_path(shadow_path, bubble_shadow);
                }
                if let Some(fill_path) = build_speech_bubble_path(
                    bounds,
                    tail_x,
                    tail_h,
                    place_above,
                    tail_lean_right,
                    0.0,
                    None,
                ) {
                    window.paint_path(fill_path, bubble_fill);
                }
                if let Some(stroke_path) = build_speech_bubble_path(
                    bounds,
                    tail_x,
                    tail_h,
                    place_above,
                    tail_lean_right,
                    0.0,
                    Some(1.6),
                ) {
                    window.paint_path(stroke_path, bubble_border);
                }
            },
        )
        .absolute()
        .inset_0();

        let mut b = div()
            .absolute()
            .left(px(rel_left))
            .w(px(bubble_w))
            .px(px(15.0))
            .text_size(gpui::rems(12.5 / 16.0))
            .line_height(gpui::rems(18.5 / 16.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(th.text)
            .child(bubble_bg)
            .child(div().relative().child(text));

        if place_above {
            b = b
                .bottom(px(sprite_h + 2.0))
                .pt(px(10.0))
                .pb(px(10.0 + tail_h));
        } else {
            b = b.top(px(sprite_h + 2.0)).pt(px(10.0 + tail_h)).pb(px(10.0));
        }

        container = container.child(b.with_animation(
            "mascot-bubble",
            motion::snappy(reduce_motion),
            |el, t| el.opacity(t),
        ));
    }

    let p_down = parent.clone();
    let p_move = parent.clone();
    let p_up = parent;
    let mut sprite_box = div()
        .id("yedu-mascot-sprite")
        .occlude()
        .relative()
        .w(px(sprite_w))
        .h(px(sprite_h))
        .cursor(CursorStyle::PointingHand)
        .on_mouse_down(MouseButton::Left, move |ev, _, cx| {
            cx.stop_propagation();
            let _ = p_down.update(cx, |this, _| {
                this.begin_mascot_drag(ev);
            });
        })
        .on_mouse_move(move |ev, win, cx| {
            let _ = p_move.update(cx, |this, cx| {
                this.update_mascot_drag(ev, win, cx);
            });
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            let _ = p_up.update(cx, |this, cx| {
                this.finish_mascot_drag(cx);
            });
        })
        .child(
            img(image)
                .w(px(sprite_w))
                .h(px(sprite_h))
                .object_fit(ObjectFit::Fill),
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
