//! Floating pixel mascot overlay for GPUI: loads all 24 day/night sprite
//! sheets from `assets/mascot/`, renders crisp 2× nearest-neighbour frames with
//! gentle idle sway, night fireflies (囊萤夜读), and a Catppuccin speech bubble
//! when clicked.

use crate::motion;
use crate::theme::{YeduTheme, hex_a, with_alpha};
use gpui::{
    AnimationExt, Bounds, CursorStyle, Div, FontWeight, Hsla, MouseButton, ObjectFit, PathBuilder,
    Pixels, RenderImage, Window, canvas, div, fill, img, point, prelude::*, px, size,
};
use hanstat::settings::{MascotDesign, Settings};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use hanstat_reading_core::mascot as core_mascot;
use hanstat_reading_core::seasonal::Season;

const FRAME_W: u32 = core_mascot::FRAME_W;
const FRAME_H: u32 = core_mascot::FRAME_H;
const FRAMES: usize = core_mascot::FRAMES;

fn source_density(design: MascotDesign) -> u32 {
    u32::from(core_mascot::source_density(design.number()))
}

/// Device pixels per 70×78 layout unit. A 2× sheet needs an even scale
/// so every source pixel occupies an equal, whole number of device pixels.
pub(crate) fn snapped_scale(design: MascotDesign, requested: f32) -> u32 {
    whole_pixel_scale(requested, source_density(design))
}

fn whole_pixel_scale(requested: f32, density: u32) -> u32 {
    (requested / density as f32).ceil().max(1.0) as u32 * density
}

fn physical_scale(settings: &Settings, scale_factor: f32) -> u32 {
    let step = settings.mascot_scale_clamped() as f32;
    let dpr = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    snapped_scale(settings.mascot_design, step * dpr)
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

/// Built-in goal-met speech text matching `assets/goal-met.opus`.
#[allow(dead_code)]
pub const GOAL_MET_TEXT: &str = core_mascot::GOAL_MET_TEXT;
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

macro_rules! jp_day_lines {
    ($prefix:literal) => {
        &[
            (
                "頑張って！",
                include_bytes!(concat!($prefix, "01.opus")) as &[u8],
            ),
            (
                "すごいね！",
                include_bytes!(concat!($prefix, "02.opus")) as &[u8],
            ),
            (
                "もう一ページ読もう！",
                include_bytes!(concat!($prefix, "03.opus")) as &[u8],
            ),
            (
                "継続は力なり！",
                include_bytes!(concat!($prefix, "04.opus")) as &[u8],
            ),
            (
                "焦らず、ゆっくりね。",
                include_bytes!(concat!($prefix, "05.opus")) as &[u8],
            ),
            (
                "今日も頑張ろうね！",
                include_bytes!(concat!($prefix, "06.opus")) as &[u8],
            ),
            (
                "昨日よりずっと上手になったよ！",
                include_bytes!(concat!($prefix, "07.opus")) as &[u8],
            ),
            (
                "信じてるよ！",
                include_bytes!(concat!($prefix, "08.opus")) as &[u8],
            ),
            (
                "諦めないで、きっとできるよ！",
                include_bytes!(concat!($prefix, "09.opus")) as &[u8],
            ),
            (
                "どんどん上手になってるね！",
                include_bytes!(concat!($prefix, "10.opus")) as &[u8],
            ),
            (
                "毎日少しずつ前へ進もう！",
                include_bytes!(concat!($prefix, "11.opus")) as &[u8],
            ),
            (
                "真剣に本を読む姿、素敵だよ！",
                include_bytes!(concat!($prefix, "12.opus")) as &[u8],
            ),
            (
                "疲れたら少し休んでね。",
                include_bytes!(concat!($prefix, "13.opus")) as &[u8],
            ),
            (
                "知らない言葉も、ゆっくり覚えよう。",
                include_bytes!(concat!($prefix, "14.opus")) as &[u8],
            ),
            (
                "わあ、本当にすごいね！",
                include_bytes!(concat!($prefix, "15.opus")) as &[u8],
            ),
            (
                "そばにいるからね。",
                include_bytes!(concat!($prefix, "16.opus")) as &[u8],
            ),
            (
                "一緒に読書しよう！",
                include_bytes!(concat!($prefix, "17.opus")) as &[u8],
            ),
            (
                "いい調子、続けていこう！",
                include_bytes!(concat!($prefix, "18.opus")) as &[u8],
            ),
            (
                "千里の道も一歩から。",
                include_bytes!(concat!($prefix, "19.opus")) as &[u8],
            ),
            (
                "習うより慣れろ、頑張ってね！",
                include_bytes!(concat!($prefix, "20.opus")) as &[u8],
            ),
            (
                "今日もいい読書にしようね！",
                include_bytes!(concat!($prefix, "21.opus")) as &[u8],
            ),
        ]
    };
}

macro_rules! jp_night_lines {
    ($prefix:literal) => {
        &[
            (
                "今夜は夜空がきれいで、読書にぴったりだね。",
                include_bytes!(concat!($prefix, "22.opus")) as &[u8],
            ),
            (
                "蛍も一緒に読書しに来たよ！",
                include_bytes!(concat!($prefix, "23.opus")) as &[u8],
            ),
            (
                "蛍の光で、もう一章読もう。",
                include_bytes!(concat!($prefix, "24.opus")) as &[u8],
            ),
            (
                "夜の読書は、また格別だね。",
                include_bytes!(concat!($prefix, "25.opus")) as &[u8],
            ),
            (
                "夜更かししすぎないで、早めに休んでね。",
                include_bytes!(concat!($prefix, "26.opus")) as &[u8],
            ),
        ]
    };
}

static MALE_DAY: &[(&str, &[u8])] = day_lines!("../../assets/mascot/line-");
static MALE_NIGHT: &[(&str, &[u8])] = night_lines!("../../assets/mascot/line-");
static FEMALE_DAY: &[(&str, &[u8])] = day_lines!("../../assets/mascot/female/line-");
static FEMALE_NIGHT: &[(&str, &[u8])] = night_lines!("../../assets/mascot/female/line-");
static JP_MALE_DAY: &[(&str, &[u8])] = jp_day_lines!("../../assets/mascot/japanese/male/line-");
static JP_MALE_NIGHT: &[(&str, &[u8])] = jp_night_lines!("../../assets/mascot/japanese/male/line-");
static JP_FEMALE_DAY: &[(&str, &[u8])] = jp_day_lines!("../../assets/mascot/japanese/female/line-");
macro_rules! kr_day_lines {
    ($prefix:literal) => {
        &[
            (
                "화이팅!",
                include_bytes!(concat!($prefix, "01.opus")) as &[u8],
            ),
            (
                "정말 대단해요!",
                include_bytes!(concat!($prefix, "02.opus")) as &[u8],
            ),
            (
                "한 페이지 더 읽어봐요!",
                include_bytes!(concat!($prefix, "03.opus")) as &[u8],
            ),
            (
                "꾸준함이 힘이에요!",
                include_bytes!(concat!($prefix, "04.opus")) as &[u8],
            ),
            (
                "천천히, 서두르지 마세요.",
                include_bytes!(concat!($prefix, "05.opus")) as &[u8],
            ),
            (
                "오늘도 같이 힘내요!",
                include_bytes!(concat!($prefix, "06.opus")) as &[u8],
            ),
            (
                "어제보다 훨씬 잘하고 있어요!",
                include_bytes!(concat!($prefix, "07.opus")) as &[u8],
            ),
            (
                "전 당신을 믿어요!",
                include_bytes!(concat!($prefix, "08.opus")) as &[u8],
            ),
            (
                "포기하지 마세요, 할 수 있어요!",
                include_bytes!(concat!($prefix, "09.opus")) as &[u8],
            ),
            (
                "점점 더 실력이 늘고 있어요!",
                include_bytes!(concat!($prefix, "10.opus")) as &[u8],
            ),
            (
                "매일 조금씩 발전하고 있어요!",
                include_bytes!(concat!($prefix, "11.opus")) as &[u8],
            ),
            (
                "열심히 책 읽는 모습이 정말 멋져요!",
                include_bytes!(concat!($prefix, "12.opus")) as &[u8],
            ),
            (
                "피곤하면 잠깐 쉬어가요.",
                include_bytes!(concat!($prefix, "13.opus")) as &[u8],
            ),
            (
                "모르는 단어도 천천히 배워봐요.",
                include_bytes!(concat!($prefix, "14.opus")) as &[u8],
            ),
            (
                "와, 정말 멋지네요!",
                include_bytes!(concat!($prefix, "15.opus")) as &[u8],
            ),
            (
                "제가 곁에 있을게요.",
                include_bytes!(concat!($prefix, "16.opus")) as &[u8],
            ),
            (
                "우리 같이 책 읽어요!",
                include_bytes!(concat!($prefix, "17.opus")) as &[u8],
            ),
            (
                "아주 좋아요, 계속 가요!",
                include_bytes!(concat!($prefix, "18.opus")) as &[u8],
            ),
            (
                "천 리 길도 한 걸음부터예요.",
                include_bytes!(concat!($prefix, "19.opus")) as &[u8],
            ),
            (
                "연습하면 익숙해져요, 힘내요!",
                include_bytes!(concat!($prefix, "20.opus")) as &[u8],
            ),
            (
                "오늘도 즐거운 독서 시간 보내요!",
                include_bytes!(concat!($prefix, "21.opus")) as &[u8],
            ),
        ]
    };
}

macro_rules! kr_night_lines {
    ($prefix:literal) => {
        &[
            (
                "오늘 밤 달빛이 참 고와서 책 읽기 딱 좋아요.",
                include_bytes!(concat!($prefix, "22.opus")) as &[u8],
            ),
            (
                "반딧불이도 같이 책 읽으러 왔어요!",
                include_bytes!(concat!($prefix, "23.opus")) as &[u8],
            ),
            (
                "반딧불이 빛 아래서 한 장 더 읽어봐요.",
                include_bytes!(concat!($prefix, "24.opus")) as &[u8],
            ),
            (
                "밤에 읽는 책은 또 다른 매력이 있죠.",
                include_bytes!(concat!($prefix, "25.opus")) as &[u8],
            ),
            (
                "너무 늦게까지 읽지 말고 일찍 쉬세요.",
                include_bytes!(concat!($prefix, "26.opus")) as &[u8],
            ),
        ]
    };
}

static JP_FEMALE_NIGHT: &[(&str, &[u8])] =
    jp_night_lines!("../../assets/mascot/japanese/female/line-");
static KR_MALE_DAY: &[(&str, &[u8])] = kr_day_lines!("../../assets/mascot/korean/male/line-");
static KR_MALE_NIGHT: &[(&str, &[u8])] = kr_night_lines!("../../assets/mascot/korean/male/line-");
static KR_FEMALE_DAY: &[(&str, &[u8])] = kr_day_lines!("../../assets/mascot/korean/female/line-");
static KR_FEMALE_NIGHT: &[(&str, &[u8])] =
    kr_night_lines!("../../assets/mascot/korean/female/line-");

macro_rules! en_day_lines {
    ($prefix:literal) => {
        &[
            (
                "You've got this!",
                include_bytes!(concat!($prefix, "01.opus")) as &[u8],
            ),
            (
                "You're doing great!",
                include_bytes!(concat!($prefix, "02.opus")) as &[u8],
            ),
            (
                "Let's read one more page!",
                include_bytes!(concat!($prefix, "03.opus")) as &[u8],
            ),
            (
                "Consistency is key!",
                include_bytes!(concat!($prefix, "04.opus")) as &[u8],
            ),
            (
                "Take it slow, no rush.",
                include_bytes!(concat!($prefix, "05.opus")) as &[u8],
            ),
            (
                "Let's do our best today too!",
                include_bytes!(concat!($prefix, "06.opus")) as &[u8],
            ),
            (
                "You're even better than yesterday!",
                include_bytes!(concat!($prefix, "07.opus")) as &[u8],
            ),
            (
                "I believe in you!",
                include_bytes!(concat!($prefix, "08.opus")) as &[u8],
            ),
            (
                "Don't give up, you can do it!",
                include_bytes!(concat!($prefix, "09.opus")) as &[u8],
            ),
            (
                "You're getting better and better!",
                include_bytes!(concat!($prefix, "10.opus")) as &[u8],
            ),
            (
                "A little progress every single day!",
                include_bytes!(concat!($prefix, "11.opus")) as &[u8],
            ),
            (
                "You look wonderful when you're focused on a book!",
                include_bytes!(concat!($prefix, "12.opus")) as &[u8],
            ),
            (
                "Take a little break if you're tired.",
                include_bytes!(concat!($prefix, "13.opus")) as &[u8],
            ),
            (
                "New words take time—learn them gently.",
                include_bytes!(concat!($prefix, "14.opus")) as &[u8],
            ),
            (
                "Whoa, that's truly impressive!",
                include_bytes!(concat!($prefix, "15.opus")) as &[u8],
            ),
            (
                "I'm right here with you.",
                include_bytes!(concat!($prefix, "16.opus")) as &[u8],
            ),
            (
                "Let's read together!",
                include_bytes!(concat!($prefix, "17.opus")) as &[u8],
            ),
            (
                "Brilliant! Keep it up!",
                include_bytes!(concat!($prefix, "18.opus")) as &[u8],
            ),
            (
                "A journey of a thousand miles begins with a single step.",
                include_bytes!(concat!($prefix, "19.opus")) as &[u8],
            ),
            (
                "Practice makes progress—keep going!",
                include_bytes!(concat!($prefix, "20.opus")) as &[u8],
            ),
            (
                "Wishing you a lovely reading session today!",
                include_bytes!(concat!($prefix, "21.opus")) as &[u8],
            ),
        ]
    };
}

macro_rules! en_night_lines {
    ($prefix:literal) => {
        &[
            (
                "What a peaceful night—perfect weather for reading.",
                include_bytes!(concat!($prefix, "22.opus")) as &[u8],
            ),
            (
                "Even the fireflies came out to read with you!",
                include_bytes!(concat!($prefix, "23.opus")) as &[u8],
            ),
            (
                "Let's read one more chapter by firefly light.",
                include_bytes!(concat!($prefix, "24.opus")) as &[u8],
            ),
            (
                "Reading at night has its own quiet magic.",
                include_bytes!(concat!($prefix, "25.opus")) as &[u8],
            ),
            (
                "Don't stay up too late—get some rest soon.",
                include_bytes!(concat!($prefix, "26.opus")) as &[u8],
            ),
        ]
    };
}

static EN_MALE_DAY: &[(&str, &[u8])] = en_day_lines!("../../assets/mascot/english/male/line-");
static EN_MALE_NIGHT: &[(&str, &[u8])] = en_night_lines!("../../assets/mascot/english/male/line-");
static EN_FEMALE_DAY: &[(&str, &[u8])] = en_day_lines!("../../assets/mascot/english/female/line-");
static EN_FEMALE_NIGHT: &[(&str, &[u8])] =
    en_night_lines!("../../assets/mascot/english/female/line-");

macro_rules! es_day_lines {
    ($prefix:literal) => {
        &[
            (
                "¡Tú puedes!",
                include_bytes!(concat!($prefix, "01.opus")) as &[u8],
            ),
            (
                "¡Lo estás haciendo genial!",
                include_bytes!(concat!($prefix, "02.opus")) as &[u8],
            ),
            (
                "¡Leamos una página más!",
                include_bytes!(concat!($prefix, "03.opus")) as &[u8],
            ),
            (
                "¡La constancia es la clave!",
                include_bytes!(concat!($prefix, "04.opus")) as &[u8],
            ),
            (
                "Poco a poco, sin prisa.",
                include_bytes!(concat!($prefix, "05.opus")) as &[u8],
            ),
            (
                "¡A darlo todo hoy también!",
                include_bytes!(concat!($prefix, "06.opus")) as &[u8],
            ),
            (
                "¡Hoy lo haces aún mejor que ayer!",
                include_bytes!(concat!($prefix, "07.opus")) as &[u8],
            ),
            (
                "¡Confío en ti!",
                include_bytes!(concat!($prefix, "08.opus")) as &[u8],
            ),
            (
                "¡No te rindas, claro que puedes!",
                include_bytes!(concat!($prefix, "09.opus")) as &[u8],
            ),
            (
                "¡Cada vez se te da mejor!",
                include_bytes!(concat!($prefix, "10.opus")) as &[u8],
            ),
            (
                "¡Un poquito de avance cada día!",
                include_bytes!(concat!($prefix, "11.opus")) as &[u8],
            ),
            (
                "¡Qué bien te ves leyendo con tantas ganas!",
                include_bytes!(concat!($prefix, "12.opus")) as &[u8],
            ),
            (
                "Si te cansas, descansa un ratito.",
                include_bytes!(concat!($prefix, "13.opus")) as &[u8],
            ),
            (
                "Las palabras nuevas se aprenden despacito.",
                include_bytes!(concat!($prefix, "14.opus")) as &[u8],
            ),
            (
                "¡Guau, de verdad impresionante!",
                include_bytes!(concat!($prefix, "15.opus")) as &[u8],
            ),
            (
                "Aquí estoy contigo.",
                include_bytes!(concat!($prefix, "16.opus")) as &[u8],
            ),
            (
                "¡Leamos juntos!",
                include_bytes!(concat!($prefix, "17.opus")) as &[u8],
            ),
            (
                "¡Estupendo, sigue así!",
                include_bytes!(concat!($prefix, "18.opus")) as &[u8],
            ),
            (
                "Un viaje de mil millas comienza con un solo paso.",
                include_bytes!(concat!($prefix, "19.opus")) as &[u8],
            ),
            (
                "La práctica hace al maestro, ¡ánimo!",
                include_bytes!(concat!($prefix, "20.opus")) as &[u8],
            ),
            (
                "¡Que disfrutes mucho la lectura de hoy!",
                include_bytes!(concat!($prefix, "21.opus")) as &[u8],
            ),
        ]
    };
}

macro_rules! es_night_lines {
    ($prefix:literal) => {
        &[
            (
                "Qué noche tan tranquila, perfecta para leer.",
                include_bytes!(concat!($prefix, "22.opus")) as &[u8],
            ),
            (
                "¡Hasta las luciérnagas vinieron a leer contigo!",
                include_bytes!(concat!($prefix, "23.opus")) as &[u8],
            ),
            (
                "Leamos un capítulo más a la luz de las luciérnagas.",
                include_bytes!(concat!($prefix, "24.opus")) as &[u8],
            ),
            (
                "Leer de noche tiene una magia especial.",
                include_bytes!(concat!($prefix, "25.opus")) as &[u8],
            ),
            (
                "No te desveles demasiado, descansa pronto.",
                include_bytes!(concat!($prefix, "26.opus")) as &[u8],
            ),
        ]
    };
}

static ES_MALE_DAY: &[(&str, &[u8])] = es_day_lines!("../../assets/mascot/spanish/male/line-");
static ES_MALE_NIGHT: &[(&str, &[u8])] = es_night_lines!("../../assets/mascot/spanish/male/line-");
static ES_FEMALE_DAY: &[(&str, &[u8])] = es_day_lines!("../../assets/mascot/spanish/female/line-");
static ES_FEMALE_NIGHT: &[(&str, &[u8])] =
    es_night_lines!("../../assets/mascot/spanish/female/line-");

macro_rules! de_day_lines {
    ($prefix:literal) => {
        &[
            (
                "Du schaffst das!",
                include_bytes!(concat!($prefix, "01.opus")) as &[u8],
            ),
            (
                "Das machst du toll!",
                include_bytes!(concat!($prefix, "02.opus")) as &[u8],
            ),
            (
                "Lesen wir noch eine Seite!",
                include_bytes!(concat!($prefix, "03.opus")) as &[u8],
            ),
            (
                "Dranbleiben lohnt sich!",
                include_bytes!(concat!($prefix, "04.opus")) as &[u8],
            ),
            (
                "Ganz in Ruhe, ohne Eile.",
                include_bytes!(concat!($prefix, "05.opus")) as &[u8],
            ),
            (
                "Heute geben wir wieder unser Bestes!",
                include_bytes!(concat!($prefix, "06.opus")) as &[u8],
            ),
            (
                "Du bist noch besser als gestern!",
                include_bytes!(concat!($prefix, "07.opus")) as &[u8],
            ),
            (
                "Ich glaube an dich!",
                include_bytes!(concat!($prefix, "08.opus")) as &[u8],
            ),
            (
                "Gib nicht auf, du kannst das!",
                include_bytes!(concat!($prefix, "09.opus")) as &[u8],
            ),
            (
                "Du wirst immer besser!",
                include_bytes!(concat!($prefix, "10.opus")) as &[u8],
            ),
            (
                "Jeden Tag ein kleiner Fortschritt!",
                include_bytes!(concat!($prefix, "11.opus")) as &[u8],
            ),
            (
                "Wie schön du beim Lesen konzentriert bist!",
                include_bytes!(concat!($prefix, "12.opus")) as &[u8],
            ),
            (
                "Wenn du müde bist, mach eine kleine Pause.",
                include_bytes!(concat!($prefix, "13.opus")) as &[u8],
            ),
            (
                "Neue Wörter lernt man ganz in Ruhe.",
                include_bytes!(concat!($prefix, "14.opus")) as &[u8],
            ),
            (
                "Wow, wirklich beeindruckend!",
                include_bytes!(concat!($prefix, "15.opus")) as &[u8],
            ),
            (
                "Ich bin direkt bei dir.",
                include_bytes!(concat!($prefix, "16.opus")) as &[u8],
            ),
            (
                "Lesen wir zusammen!",
                include_bytes!(concat!($prefix, "17.opus")) as &[u8],
            ),
            (
                "Wunderbar, weiter so!",
                include_bytes!(concat!($prefix, "18.opus")) as &[u8],
            ),
            (
                "Auch der längste Weg beginnt mit dem ersten Schritt.",
                include_bytes!(concat!($prefix, "19.opus")) as &[u8],
            ),
            (
                "Übung macht den Meister, weiter so!",
                include_bytes!(concat!($prefix, "20.opus")) as &[u8],
            ),
            (
                "Ich wünsche dir eine schöne Lesezeit heute!",
                include_bytes!(concat!($prefix, "21.opus")) as &[u8],
            ),
        ]
    };
}

macro_rules! de_night_lines {
    ($prefix:literal) => {
        &[
            (
                "Was für eine ruhige Nacht—perfekt zum Lesen.",
                include_bytes!(concat!($prefix, "22.opus")) as &[u8],
            ),
            (
                "Sogar die Glühwürmchen lesen mit dir!",
                include_bytes!(concat!($prefix, "23.opus")) as &[u8],
            ),
            (
                "Lesen wir im Glühwürmchenlicht noch ein Kapitel.",
                include_bytes!(concat!($prefix, "24.opus")) as &[u8],
            ),
            (
                "Nachts zu lesen hat seinen ganz eigenen Zauber.",
                include_bytes!(concat!($prefix, "25.opus")) as &[u8],
            ),
            (
                "Lies nicht zu lange, ruh dich bald aus.",
                include_bytes!(concat!($prefix, "26.opus")) as &[u8],
            ),
        ]
    };
}

static DE_MALE_DAY: &[(&str, &[u8])] = de_day_lines!("../../assets/mascot/german/male/line-");
static DE_MALE_NIGHT: &[(&str, &[u8])] = de_night_lines!("../../assets/mascot/german/male/line-");
static DE_FEMALE_DAY: &[(&str, &[u8])] = de_day_lines!("../../assets/mascot/german/female/line-");
static DE_FEMALE_NIGHT: &[(&str, &[u8])] =
    de_night_lines!("../../assets/mascot/german/female/line-");

macro_rules! fr_day_lines {
    ($prefix:literal) => {
        &[
            (
                "Allez, courage !",
                include_bytes!(concat!($prefix, "01.opus")) as &[u8],
            ),
            (
                "Tu te débrouilles super bien !",
                include_bytes!(concat!($prefix, "02.opus")) as &[u8],
            ),
            (
                "Allez, encore une page !",
                include_bytes!(concat!($prefix, "03.opus")) as &[u8],
            ),
            (
                "La persévérance finit toujours par payer !",
                include_bytes!(concat!($prefix, "04.opus")) as &[u8],
            ),
            (
                "Prends ton temps, sans te presser.",
                include_bytes!(concat!($prefix, "05.opus")) as &[u8],
            ),
            (
                "Faisons de notre mieux aujourd'hui aussi !",
                include_bytes!(concat!($prefix, "06.opus")) as &[u8],
            ),
            (
                "Tu fais encore mieux qu'hier !",
                include_bytes!(concat!($prefix, "07.opus")) as &[u8],
            ),
            (
                "Je crois en toi !",
                include_bytes!(concat!($prefix, "08.opus")) as &[u8],
            ),
            (
                "Ne lâche rien, tu peux y arriver !",
                include_bytes!(concat!($prefix, "09.opus")) as &[u8],
            ),
            (
                "Tu progresses de jour en jour !",
                include_bytes!(concat!($prefix, "10.opus")) as &[u8],
            ),
            (
                "Un petit pas en avant chaque jour !",
                include_bytes!(concat!($prefix, "11.opus")) as &[u8],
            ),
            (
                "C'est beau de te voir lire avec tant d'attention !",
                include_bytes!(concat!($prefix, "12.opus")) as &[u8],
            ),
            (
                "Si la fatigue arrive, fais une petite pause.",
                include_bytes!(concat!($prefix, "13.opus")) as &[u8],
            ),
            (
                "Les nouveaux mots s'apprennent doucement.",
                include_bytes!(concat!($prefix, "14.opus")) as &[u8],
            ),
            (
                "Waouh, c'est vraiment impressionnant !",
                include_bytes!(concat!($prefix, "15.opus")) as &[u8],
            ),
            (
                "Je suis juste là, à tes côtés.",
                include_bytes!(concat!($prefix, "16.opus")) as &[u8],
            ),
            (
                "Lisons ensemble !",
                include_bytes!(concat!($prefix, "17.opus")) as &[u8],
            ),
            (
                "Super, continue comme ça !",
                include_bytes!(concat!($prefix, "18.opus")) as &[u8],
            ),
            (
                "Petit à petit, l'oiseau fait son nid.",
                include_bytes!(concat!($prefix, "19.opus")) as &[u8],
            ),
            (
                "C'est en forgeant qu'on devient forgeron !",
                include_bytes!(concat!($prefix, "20.opus")) as &[u8],
            ),
            (
                "Je te souhaite une belle lecture aujourd'hui !",
                include_bytes!(concat!($prefix, "21.opus")) as &[u8],
            ),
        ]
    };
}

macro_rules! fr_night_lines {
    ($prefix:literal) => {
        &[
            (
                "La nuit est si belle, parfaite pour lire.",
                include_bytes!(concat!($prefix, "22.opus")) as &[u8],
            ),
            (
                "Les lucioles sont venues lire avec toi !",
                include_bytes!(concat!($prefix, "23.opus")) as &[u8],
            ),
            (
                "À la lueur des lucioles, encore un chapitre.",
                include_bytes!(concat!($prefix, "24.opus")) as &[u8],
            ),
            (
                "Lire la nuit a vraiment un charme particulier.",
                include_bytes!(concat!($prefix, "25.opus")) as &[u8],
            ),
            (
                "Ne lis pas trop tard, repose-toi bien.",
                include_bytes!(concat!($prefix, "26.opus")) as &[u8],
            ),
        ]
    };
}

static FR_MALE_DAY: &[(&str, &[u8])] = fr_day_lines!("../../assets/mascot/french/male/line-");
static FR_MALE_NIGHT: &[(&str, &[u8])] = fr_night_lines!("../../assets/mascot/french/male/line-");
static FR_FEMALE_DAY: &[(&str, &[u8])] = fr_day_lines!("../../assets/mascot/french/female/line-");
static FR_FEMALE_NIGHT: &[(&str, &[u8])] =
    fr_night_lines!("../../assets/mascot/french/female/line-");

macro_rules! id_day_lines {
    ($prefix:literal) => {
        &[
            (
                "Selamat pagi! Satu halaman lagi sebelum kopi dingin.",
                include_bytes!(concat!($prefix, "01.opus")) as &[u8],
            ),
            (
                "Pelan-pelan saja, yang penting setiap kalimat terasa.",
                include_bytes!(concat!($prefix, "02.opus")) as &[u8],
            ),
            (
                "Hari yang cerah untuk menambah kosakata baru.",
                include_bytes!(concat!($prefix, "03.opus")) as &[u8],
            ),
            (
                "Yuk lanjutkan bab yang kemarin sempat terhenti!",
                include_bytes!(concat!($prefix, "04.opus")) as &[u8],
            ),
            (
                "Satu paragraf lagi, siapa tahu ada kata favorit baru.",
                include_bytes!(concat!($prefix, "05.opus")) as &[u8],
            ),
            (
                "Membaca sebentar setiap hari jauh lebih ampuh daripada sekaligus.",
                include_bytes!(concat!($prefix, "06.opus")) as &[u8],
            ),
            (
                "Kalau ada kata asing, ketuk saja—tidak perlu menebak sendiri.",
                include_bytes!(concat!($prefix, "07.opus")) as &[u8],
            ),
            (
                "Semangat! Progresmu hari ini sudah mulai terasa.",
                include_bytes!(concat!($prefix, "08.opus")) as &[u8],
            ),
            (
                "Ceritanya makin seru, jangan sampai ketinggalan!",
                include_bytes!(concat!($prefix, "09.opus")) as &[u8],
            ),
            (
                "Tarik napas dulu, lalu nikmati halaman berikutnya.",
                include_bytes!(concat!($prefix, "10.opus")) as &[u8],
            ),
            (
                "Kata demi kata, lama-lama jadi bukit.",
                include_bytes!(concat!($prefix, "11.opus")) as &[u8],
            ),
            (
                "Asyik juga ya, membaca sambil santai begini.",
                include_bytes!(concat!($prefix, "12.opus")) as &[u8],
            ),
            (
                "Wah, sudah sejauh ini membacanya—keren!",
                include_bytes!(concat!($prefix, "13.opus")) as &[u8],
            ),
            (
                "Jangan lupa istirahat ya kalau mata sudah lelah.",
                include_bytes!(concat!($prefix, "14.opus")) as &[u8],
            ),
            (
                "Sedikit demi sedikit, besok pasti masih ingat.",
                include_bytes!(concat!($prefix, "15.opus")) as &[u8],
            ),
            (
                "Tutup hari dengan beberapa halaman yang menyenangkan.",
                include_bytes!(concat!($prefix, "16.opus")) as &[u8],
            ),
            (
                "Kalau sudah lelah, tandai halamannya—nanti kita lanjut lagi.",
                include_bytes!(concat!($prefix, "17.opus")) as &[u8],
            ),
            (
                "Suasana tenang membuat setiap kalimat terasa lebih dekat.",
                include_bytes!(concat!($prefix, "18.opus")) as &[u8],
            ),
            (
                "Satu bab lagi, yuk!",
                include_bytes!(concat!($prefix, "19.opus")) as &[u8],
            ),
            (
                "Hebat, masih sempat menyisihkan waktu membaca hari ini.",
                include_bytes!(concat!($prefix, "20.opus")) as &[u8],
            ),
            (
                "Pelan saja, tidak ada yang mengejar.",
                include_bytes!(concat!($prefix, "21.opus")) as &[u8],
            ),
        ]
    };
}

macro_rules! id_night_lines {
    ($prefix:literal) => {
        &[
            (
                "Selamat malam. Waktu yang tenang untuk membaca pelan-pelan.",
                include_bytes!(concat!($prefix, "22.opus")) as &[u8],
            ),
            (
                "Lampu temaram dan satu bab lagi sebelum tidur.",
                include_bytes!(concat!($prefix, "23.opus")) as &[u8],
            ),
            (
                "Malam ini cocok untuk cerita yang ringan dan hangat.",
                include_bytes!(concat!($prefix, "24.opus")) as &[u8],
            ),
            (
                "Sunyi malam begini enak sekali untuk meresapi bacaan.",
                include_bytes!(concat!($prefix, "25.opus")) as &[u8],
            ),
            (
                "Semoga bacaan malam ini membawa mimpi indah.",
                include_bytes!(concat!($prefix, "26.opus")) as &[u8],
            ),
        ]
    };
}

static ID_MALE_DAY: &[(&str, &[u8])] = id_day_lines!("../../assets/mascot/indonesian/male/line-");
static ID_MALE_NIGHT: &[(&str, &[u8])] =
    id_night_lines!("../../assets/mascot/indonesian/male/line-");
static ID_FEMALE_DAY: &[(&str, &[u8])] =
    id_day_lines!("../../assets/mascot/indonesian/female/line-");
static ID_FEMALE_NIGHT: &[(&str, &[u8])] =
    id_night_lines!("../../assets/mascot/indonesian/female/line-");

fn exclusive_clips(
    voice: core_mascot::ExclusiveVoice,
) -> &'static [&'static [u8]; core_mascot::EXCLUSIVE_COUNT] {
    use core_mascot::ExclusiveVoice;
    macro_rules! clips {
        ($prefix:literal) => {
            &[
                include_bytes!(concat!($prefix, "01.opus")),
                include_bytes!(concat!($prefix, "02.opus")),
                include_bytes!(concat!($prefix, "03.opus")),
                include_bytes!(concat!($prefix, "04.opus")),
                include_bytes!(concat!($prefix, "05.opus")),
            ]
        };
    }
    match voice {
        ExclusiveVoice::Wuxian => clips!("../../assets/mascot/flute-guqin/wuxian-"),
        ExclusiveVoice::Wangji => clips!("../../assets/mascot/flute-guqin/wangji-"),
        ExclusiveVoice::WangLin => clips!("../../assets/mascot/wanglin/line-"),
        ExclusiveVoice::Zhaoye => clips!("../../assets/mascot/lantern-crane/zhaoye-"),
        ExclusiveVoice::Yunjian => clips!("../../assets/mascot/lantern-crane/yunjian-"),
    }
}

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
) -> Result<(CustomMascotLine, Option<String>), String> {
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

    let mut synth_warn: Option<String> = None;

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
            crate::tts_engine::TtsSource::System => {
                let (f32s, rate) = hanstat::tts_core::system::synth_pcm(
                    &text,
                    (!tts_cfg.system_voice.is_empty()).then_some(tts_cfg.system_voice.as_str()),
                    tts_cfg.active_slot.lang(),
                    tts_cfg.active_slot == crate::tts_engine::VoiceLangSlot::Traditional,
                )?;
                let resampled = if rate == hanstat::tts_core::opus::RATE {
                    f32s
                } else {
                    hanstat::tts_core::audio::resample(&f32s, rate, hanstat::tts_core::opus::RATE)
                };
                let i16s: Vec<i16> = resampled
                    .iter()
                    .map(|x| (x * 32767.0).round().clamp(-32768.0, 32767.0) as i16)
                    .collect();
                let vname = if tts_cfg.system_voice.is_empty() {
                    "default".to_owned()
                } else {
                    tts_cfg.system_voice.clone()
                };
                Ok((i16s, format!("system:{vname}"), format!("System ({vname})")))
            }
        };

        match pcm_res {
            Ok((pcm, v_id, v_lbl)) if !pcm.is_empty() => {
                secs = pcm.len() as f64 / f64::from(hanstat::tts_core::opus::RATE);
                let ogg = hanstat::tts_core::opus::encode(&pcm)?;
                let dir = hanstat::models::app_dir().join("mascot-lines");
                let _ = std::fs::create_dir_all(&dir);
                hanstat::saver::write(&dir.join(format!("{id}.opus")), ogg)?;
                voice = v_id;
                voice_label = v_lbl;
            }
            Ok(_) => {
                synth_warn = Some("TTS returned empty audio".to_owned());
            }
            Err(e) => {
                synth_warn = Some(e);
            }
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
    Ok((line, synth_warn))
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

/// Loudness samples per second for lip-sync (20 ms RMS windows, matching the legacy UI).
const LEVELS: usize = 50;

/// A mascot voice clip currently playing: exposes normalized real-time loudness
/// (`0.0..=1.0`) for volume-driven mouth animation, plus cancellation and completion.
#[derive(Default)]
pub struct MascotVoice {
    levels: Mutex<Option<(Instant, Vec<f32>)>>,
    stop: Arc<AtomicBool>,
    done: AtomicBool,
}

impl MascotVoice {
    /// Current normalized loudness (`0.0..=1.0`), or `None` before playback
    /// begins, once stopped, or once the clip has ended.
    pub fn level(&self) -> Option<f32> {
        if self.stop.load(Ordering::Relaxed) || self.done.load(Ordering::Relaxed) {
            return None;
        }
        let l = self.levels.lock().ok()?;
        let (start, levels) = l.as_ref()?;
        let i = (start.elapsed().as_secs_f32() * LEVELS as f32) as usize;
        levels.get(i).copied()
    }

    /// Stop playback immediately.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Whether playback finished, was stopped, or failed to start.
    pub fn done(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }
}

/// Compute normalized RMS loudness (`0.0..=1.0`) of `pcm` at [`LEVELS`] Hz.
fn compute_levels(pcm: &[f32], rate: u32) -> Vec<f32> {
    if pcm.is_empty() {
        return Vec::new();
    }
    let n = (rate as usize / LEVELS).max(1);
    let mut out: Vec<f32> = pcm
        .chunks(n)
        .map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let top = out.iter().copied().fold(0.0f32, f32::max);
    if top > 0.0 {
        out.iter_mut().for_each(|x| *x /= top);
    }
    out
}

/// Mouth row offset (`0` = closed, `1` = half open, `2` = wide open) for a voice loudness.
fn mouth_for_level(level: f32) -> usize {
    match level {
        l if l < 0.2 => 0,
        l if l < 0.5 => 1,
        _ => 2,
    }
}

/// Duration in seconds of a mono Ogg Opus clip, read from its last Ogg page's
/// 48 kHz granule position minus `OpusHead` pre-skip (zero audio decoding).
pub fn clip_secs(clip: &[u8]) -> f64 {
    let find = |pat: &[u8], last: bool| {
        let mut at = clip.windows(pat.len());
        if last {
            at.rposition(|w| w == pat)
        } else {
            at.position(|w| w == pat)
        }
    };
    let end = find(b"OggS", true)
        .and_then(|i| clip.get(i + 6..i + 14))
        .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()));
    let skip = find(b"OpusHead", false)
        .and_then(|i| clip.get(i + 10..i + 12))
        .map_or(0, |b| u16::from_le_bytes(b.try_into().unwrap()));
    end.saturating_sub(skip.into()) as f64 / 48_000.0
}

fn spawn_voice<F>(decode_fn: F) -> Arc<MascotVoice>
where
    F: FnOnce() -> Option<(Vec<f32>, u32)> + Send + 'static,
{
    static ACTIVE_STOP: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();
    let voice = Arc::new(MascotVoice {
        levels: Mutex::new(None),
        stop: Arc::new(AtomicBool::new(false)),
        done: AtomicBool::new(false),
    });
    let slot = ACTIVE_STOP.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        if let Some(prev) = guard.take() {
            prev.store(true, Ordering::Relaxed);
        }
        *guard = Some(voice.stop.clone());
    }
    if cfg!(test) {
        return voice;
    }
    let v = voice.clone();
    let spawned = std::thread::Builder::new()
        .name("mascot-voice".into())
        .spawn(move || {
            if !v.stop.load(Ordering::Relaxed)
                && let Some((samples, rate)) = decode_fn()
                && !samples.is_empty()
                && !v.stop.load(Ordering::Relaxed)
            {
                let lvls = compute_levels(&samples, rate);
                let v_start = v.clone();
                let _ = crate::tts_engine::play_f32_samples_with_start(
                    &samples,
                    rate,
                    &v.stop,
                    move || {
                        if let Ok(mut g) = v_start.levels.lock() {
                            *g = Some((Instant::now(), lvls));
                        }
                    },
                );
            }
            v.done.store(true, Ordering::Relaxed);
        });
    if spawned.is_err() {
        voice.done.store(true, Ordering::Relaxed);
    }
    voice
}

/// Decode and play an Ogg Opus clip asynchronously on a detached thread,
/// cancelling any previously playing mascot voice clip first, and returning
/// a [`MascotVoice`] handle for real-time volume-driven lip-sync.
pub fn play_opus_bytes_voice(bytes: Vec<u8>) -> Arc<MascotVoice> {
    spawn_voice(move || hanstat::tts_core::opus::decode(bytes).ok())
}

/// Decode and play an Ogg Opus clip from disk asynchronously, returning a
/// [`MascotVoice`] handle for real-time volume-driven lip-sync.
pub fn play_opus_file_voice(path: PathBuf) -> Arc<MascotVoice> {
    spawn_voice(move || {
        let bytes = std::fs::read(path).ok()?;
        hanstat::tts_core::opus::decode(bytes).ok()
    })
}

/// Decode and play an Ogg Opus clip asynchronously on a detached thread,
/// cancelling any previously playing mascot voice clip first so lines never overlap.
pub fn play_opus_bytes_bg(bytes: Vec<u8>) {
    let _ = play_opus_bytes_voice(bytes);
}

/// Resolve the goal-met message and play its voice clip (custom `goal-sound.opus`
/// if made for the current settings, otherwise built-in `assets/goal-met.opus`),
/// returning `(spoken_text, duration_secs, voice)`.
pub fn play_goal_met_voice(
    design: MascotDesign,
    goal_sound_voice: Option<&str>,
    goal_sound_text: &str,
    goal_sound_made: &str,
    play_sound: bool,
) -> (String, f64, Option<Arc<MascotVoice>>) {
    let default_text = core_mascot::goal_met_text(design.number());
    let trimmed = goal_sound_text.trim();
    let custom_text = if trimmed.is_empty() {
        default_text
    } else {
        trimmed
    };
    let custom_key = goal_sound_voice.map(|v| format!("{v}\n{custom_text}"));
    // No voice chosen here, yet a file: it came from another device.
    let use_file = goal_sound_voice.is_none_or(|v| v == "file");
    let use_made =
        use_file || (custom_key.as_deref() == Some(goal_sound_made) && !goal_sound_made.is_empty());
    let custom_path = hanstat::models::app_dir().join("goal-sound.opus");

    if use_made && let Ok(bytes) = hanstat::saver::read(&custom_path) {
        if bytes.starts_with(b"OggS") {
            let secs = clip_secs(&bytes).clamp(1.5, 8.0);
            let voice = play_sound.then(|| play_opus_bytes_voice(bytes));
            return (custom_text.to_owned(), secs, voice);
        }
        // The phone keeps a chosen sound as it is: MP3 or WAV.
        let clip = if bytes.starts_with(b"RIFF") {
            hanstat::tts_core::system::decode_wav_mono(&bytes).ok()
        } else {
            hanstat::tts_core::audio::decode_mp3(bytes).ok()
        };
        if let Some((samples, rate)) = clip.filter(|c| !c.0.is_empty() && c.1 > 0) {
            let secs = (samples.len() as f64 / f64::from(rate)).clamp(1.5, 8.0);
            let voice = play_sound.then(|| spawn_voice(move || Some((samples, rate))));
            return (custom_text.to_owned(), secs, voice);
        }
    }

    let secs = clip_secs(GOAL_MET_OPUS).clamp(2.5, 6.0);
    let voice = play_sound.then(|| play_opus_bytes_voice(GOAL_MET_OPUS.to_vec()));
    (default_text.to_owned(), secs, voice)
}

/// A cheer for something other than the daily goal, which keeps its own words.
/// One of the user's own voiced lines for this mascot, or a silent bubble.
pub fn achievement_cheer(
    design: MascotDesign,
    lines: &[CustomMascotLine],
    text: &str,
    sound: bool,
) -> (String, f64, Option<Arc<MascotVoice>>) {
    let mut mine = lines
        .iter()
        .filter(|l| l.voice != "silent" && (l.mascots.is_empty() || l.mascots.contains(&design)));
    match mine.next().filter(|_| sound) {
        Some(l) => (
            format!("{text}\n{}", l.text),
            l.secs.clamp(4., 10.),
            Some(play_opus_file_voice(l.clip_path())),
        ),
        None => (text.to_owned(), 5., None),
    }
}

/// Import an arbitrary audio file (`.opus`, `.ogg`, `.wav`, `.mp3`) as the custom daily-goal sound,
/// transcoding to 24 kHz Opus (`goal-sound.opus`) so it plays reliably and syncs with Android.
pub fn import_custom_goal_sound_file(path: &std::path::Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read audio file: {e}"))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let opus_bytes = if ext == "opus" {
        let _ = hanstat::tts_core::opus::decode(bytes.clone())
            .map_err(|e| format!("Invalid Opus audio: {e}"))?;
        bytes
    } else {
        let (samples, rate) = if ext == "wav" {
            hanstat::tts_core::system::decode_wav_mono(&bytes)?
        } else if ext == "ogg" {
            hanstat::tts_core::opus::decode(bytes)
                .map_err(|e| format!("Could not decode Ogg/Opus: {e}"))?
        } else {
            hanstat::tts_core::audio::decode_mp3(bytes)
                .map_err(|e| format!("Could not decode audio: {e}"))?
        };
        if samples.is_empty() {
            return Err("Audio file contained no samples".to_owned());
        }
        let resampled = if rate == hanstat::tts_core::opus::RATE {
            samples
        } else {
            hanstat::tts_core::audio::resample(&samples, rate, hanstat::tts_core::opus::RATE)
        };
        let max_samples = (hanstat::tts_core::opus::RATE as usize) * 12;
        let i16s: Vec<i16> = resampled
            .iter()
            .take(max_samples)
            .map(|x| (x * 32767.0).round().clamp(-32768.0, 32767.0) as i16)
            .collect();
        hanstat::tts_core::opus::encode(&i16s)?
    };
    let dest = hanstat::models::app_dir().join("goal-sound.opus");
    hanstat::saver::write(&dest, opus_bytes).map_err(|e| format!("Could not save goal sound: {e}"))
}

/// Synthesise custom daily-goal cheer text using the active TTS engine and save to `goal-sound.opus`.
pub fn synthesize_goal_sound_blocking(
    text: &str,
    tts_cfg: &crate::tts_engine::TtsConfig,
) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("Enter cheer text first".to_owned());
    }
    let (pcm, voice_id): (Vec<i16>, String) = match tts_cfg.source {
        crate::tts_engine::TtsSource::Azure => {
            let key = hanstat::tts_core::key::load()
                .ok()
                .flatten()
                .ok_or_else(|| "Azure Speech key not configured".to_owned())?;
            let voice = tts_cfg.active_azure_voice().to_owned();
            let mp3 = hanstat::tts_core::azure::Azure::new(&tts_cfg.region, &key)
                .synth(trimmed, &voice, 0)
                .map_err(|e| e.to_string())?;
            let (f32s, rate) = crate::tts_engine::decode_mp3_mono(mp3)?;
            let resampled = if rate == hanstat::tts_core::opus::RATE {
                f32s
            } else {
                hanstat::tts_core::audio::resample(&f32s, rate, hanstat::tts_core::opus::RATE)
            };
            let i16s = resampled
                .iter()
                .map(|x| (x * 32767.0).round().clamp(-32768.0, 32767.0) as i16)
                .collect();
            (i16s, format!("azure:{voice}"))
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
            let pcm = hanstat::tts_core::local::preview(trimmed, &ls)?;
            let v = if let Some(d) = &tts_cfg.local_designed {
                format!("designed:{d}")
            } else {
                format!("speaker:{}", tts_cfg.local_speaker)
            };
            (pcm, v)
        }
        crate::tts_engine::TtsSource::System => {
            let (f32s, rate) = hanstat::tts_core::system::synth_pcm(
                trimmed,
                (!tts_cfg.system_voice.is_empty()).then_some(tts_cfg.system_voice.as_str()),
                tts_cfg.active_slot.lang(),
                tts_cfg.active_slot == crate::tts_engine::VoiceLangSlot::Traditional,
            )?;
            let resampled = if rate == hanstat::tts_core::opus::RATE {
                f32s
            } else {
                hanstat::tts_core::audio::resample(&f32s, rate, hanstat::tts_core::opus::RATE)
            };
            let i16s = resampled
                .iter()
                .map(|x| (x * 32767.0).round().clamp(-32768.0, 32767.0) as i16)
                .collect();
            let vname = if tts_cfg.system_voice.is_empty() {
                "default"
            } else {
                tts_cfg.system_voice.as_str()
            };
            (i16s, format!("system:{vname}"))
        }
    };
    if pcm.is_empty() {
        return Err("TTS returned empty audio".to_owned());
    }
    let ogg = hanstat::tts_core::opus::encode(&pcm)?;
    let dest = hanstat::models::app_dir().join("goal-sound.opus");
    hanstat::saver::write(&dest, ogg).map_err(|e| format!("Could not save goal sound: {e}"))?;
    Ok(voice_id)
}

pub fn clear_custom_goal_sound() {
    let dest = hanstat::models::app_dir().join("goal-sound.opus");
    let _ = std::fs::remove_file(dest);
}

/// Play the bundled goal-met celebratory clip (`assets/goal-met.opus`).
#[allow(dead_code)]
pub fn play_goal_met_chime() {
    play_opus_bytes_bg(GOAL_MET_OPUS.to_vec());
}

fn sheet_bytes(design: MascotDesign, night: bool) -> &'static [u8] {
    match (design, night) {
        (MascotDesign::Design1, false) => {
            include_bytes!("../../assets/mascot/flute-guqin/wuxian-chibi-day.png")
        }
        (MascotDesign::Design1, true) => {
            include_bytes!("../../assets/mascot/flute-guqin/wuxian-chibi-night.png")
        }
        (MascotDesign::Design59, false) => {
            include_bytes!("../../assets/mascot/flute-guqin/wangji-chibi-day.png")
        }
        (MascotDesign::Design59, true) => {
            include_bytes!("../../assets/mascot/flute-guqin/wangji-chibi-night.png")
        }
        (MascotDesign::Design60, false) => {
            include_bytes!("../../assets/mascot/flute-guqin/wuxian-day.png")
        }
        (MascotDesign::Design60, true) => {
            include_bytes!("../../assets/mascot/flute-guqin/wuxian-night.png")
        }
        (MascotDesign::Design61, false) => {
            include_bytes!("../../assets/mascot/flute-guqin/wangji-day.png")
        }
        (MascotDesign::Design61, true) => {
            include_bytes!("../../assets/mascot/flute-guqin/wangji-night.png")
        }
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
        (MascotDesign::Design12, false) => {
            include_bytes!("../../assets/mascot/japanese/samurai-day.png")
        }
        (MascotDesign::Design12, true) => {
            include_bytes!("../../assets/mascot/japanese/samurai-night.png")
        }
        (MascotDesign::Design13, false) => {
            include_bytes!("../../assets/mascot/japanese/onmyoji-day.png")
        }
        (MascotDesign::Design13, true) => {
            include_bytes!("../../assets/mascot/japanese/onmyoji-night.png")
        }
        (MascotDesign::Design14, false) => {
            include_bytes!("../../assets/mascot/japanese/kabuto-day.png")
        }
        (MascotDesign::Design14, true) => {
            include_bytes!("../../assets/mascot/japanese/kabuto-night.png")
        }
        (MascotDesign::Design15, false) => {
            include_bytes!("../../assets/mascot/japanese/miko-day.png")
        }
        (MascotDesign::Design15, true) => {
            include_bytes!("../../assets/mascot/japanese/miko-night.png")
        }
        (MascotDesign::Design16, false) => {
            include_bytes!("../../assets/mascot/japanese/sakura-day.png")
        }
        (MascotDesign::Design16, true) => {
            include_bytes!("../../assets/mascot/japanese/sakura-night.png")
        }
        (MascotDesign::Design17, false) => {
            include_bytes!("../../assets/mascot/japanese/kitsune-day.png")
        }
        (MascotDesign::Design17, true) => {
            include_bytes!("../../assets/mascot/japanese/kitsune-night.png")
        }
        (MascotDesign::Design18, false) => {
            include_bytes!("../../assets/mascot/japanese/hinako-day.png")
        }
        (MascotDesign::Design18, true) => {
            include_bytes!("../../assets/mascot/japanese/hinako-night.png")
        }
        (MascotDesign::Design19, false) => {
            include_bytes!("../../assets/mascot/korean/seonbi-day.png")
        }
        (MascotDesign::Design19, true) => {
            include_bytes!("../../assets/mascot/korean/seonbi-night.png")
        }
        (MascotDesign::Design20, false) => {
            include_bytes!("../../assets/mascot/korean/musa-day.png")
        }
        (MascotDesign::Design20, true) => {
            include_bytes!("../../assets/mascot/korean/musa-night.png")
        }
        (MascotDesign::Design21, false) => {
            include_bytes!("../../assets/mascot/korean/hwarang-day.png")
        }
        (MascotDesign::Design21, true) => {
            include_bytes!("../../assets/mascot/korean/hwarang-night.png")
        }
        (MascotDesign::Design22, false) => {
            include_bytes!("../../assets/mascot/korean/hwagwan-day.png")
        }
        (MascotDesign::Design22, true) => {
            include_bytes!("../../assets/mascot/korean/hwagwan-night.png")
        }
        (MascotDesign::Design23, false) => {
            include_bytes!("../../assets/mascot/korean/dangui-day.png")
        }
        (MascotDesign::Design23, true) => {
            include_bytes!("../../assets/mascot/korean/dangui-night.png")
        }
        (MascotDesign::Design24, false) => {
            include_bytes!("../../assets/mascot/korean/janggu-day.png")
        }
        (MascotDesign::Design24, true) => {
            include_bytes!("../../assets/mascot/korean/janggu-night.png")
        }
        (MascotDesign::Design25, false) => {
            include_bytes!("../../assets/mascot/english/detective-day.png")
        }
        (MascotDesign::Design25, true) => {
            include_bytes!("../../assets/mascot/english/detective-night.png")
        }
        (MascotDesign::Design26, false) => {
            include_bytes!("../../assets/mascot/english/knight-day.png")
        }
        (MascotDesign::Design26, true) => {
            include_bytes!("../../assets/mascot/english/knight-night.png")
        }
        (MascotDesign::Design27, false) => {
            include_bytes!("../../assets/mascot/english/bard-day.png")
        }
        (MascotDesign::Design27, true) => {
            include_bytes!("../../assets/mascot/english/bard-night.png")
        }
        (MascotDesign::Design28, false) => {
            include_bytes!("../../assets/mascot/english/regency-day.png")
        }
        (MascotDesign::Design28, true) => {
            include_bytes!("../../assets/mascot/english/regency-night.png")
        }
        (MascotDesign::Design29, false) => {
            include_bytes!("../../assets/mascot/english/wonderland-day.png")
        }
        (MascotDesign::Design29, true) => {
            include_bytes!("../../assets/mascot/english/wonderland-night.png")
        }
        (MascotDesign::Design30, false) => {
            include_bytes!("../../assets/mascot/english/oxford-day.png")
        }
        (MascotDesign::Design30, true) => {
            include_bytes!("../../assets/mascot/english/oxford-night.png")
        }
        (MascotDesign::Design31, false) => {
            include_bytes!("../../assets/mascot/spanish/caballero-day.png")
        }
        (MascotDesign::Design31, true) => {
            include_bytes!("../../assets/mascot/spanish/caballero-night.png")
        }
        (MascotDesign::Design32, false) => {
            include_bytes!("../../assets/mascot/spanish/guitarrista-day.png")
        }
        (MascotDesign::Design32, true) => {
            include_bytes!("../../assets/mascot/spanish/guitarrista-night.png")
        }
        (MascotDesign::Design33, false) => {
            include_bytes!("../../assets/mascot/spanish/navegante-day.png")
        }
        (MascotDesign::Design33, true) => {
            include_bytes!("../../assets/mascot/spanish/navegante-night.png")
        }
        (MascotDesign::Design34, false) => {
            include_bytes!("../../assets/mascot/spanish/flamenca-day.png")
        }
        (MascotDesign::Design34, true) => {
            include_bytes!("../../assets/mascot/spanish/flamenca-night.png")
        }
        (MascotDesign::Design35, false) => {
            include_bytes!("../../assets/mascot/spanish/fallera-day.png")
        }
        (MascotDesign::Design35, true) => {
            include_bytes!("../../assets/mascot/spanish/fallera-night.png")
        }
        (MascotDesign::Design36, false) => {
            include_bytes!("../../assets/mascot/spanish/mantilla-day.png")
        }
        (MascotDesign::Design36, true) => {
            include_bytes!("../../assets/mascot/spanish/mantilla-night.png")
        }
        (MascotDesign::Design37, false) => {
            include_bytes!("../../assets/mascot/german/landsknecht-day.png")
        }
        (MascotDesign::Design37, true) => {
            include_bytes!("../../assets/mascot/german/landsknecht-night.png")
        }
        (MascotDesign::Design38, false) => {
            include_bytes!("../../assets/mascot/german/komponist-day.png")
        }
        (MascotDesign::Design38, true) => {
            include_bytes!("../../assets/mascot/german/komponist-night.png")
        }
        (MascotDesign::Design39, false) => {
            include_bytes!("../../assets/mascot/german/wanderer-day.png")
        }
        (MascotDesign::Design39, true) => {
            include_bytes!("../../assets/mascot/german/wanderer-night.png")
        }
        (MascotDesign::Design40, false) => {
            include_bytes!("../../assets/mascot/german/dirndl-day.png")
        }
        (MascotDesign::Design40, true) => {
            include_bytes!("../../assets/mascot/german/dirndl-night.png")
        }
        (MascotDesign::Design41, false) => {
            include_bytes!("../../assets/mascot/german/bollenhut-day.png")
        }
        (MascotDesign::Design41, true) => {
            include_bytes!("../../assets/mascot/german/bollenhut-night.png")
        }
        (MascotDesign::Design42, false) => {
            include_bytes!("../../assets/mascot/german/maerchen-day.png")
        }
        (MascotDesign::Design42, true) => {
            include_bytes!("../../assets/mascot/german/maerchen-night.png")
        }
        (MascotDesign::Design43, false) => {
            include_bytes!("../../assets/mascot/french/musketeer-day.png")
        }
        (MascotDesign::Design43, true) => {
            include_bytes!("../../assets/mascot/french/musketeer-night.png")
        }
        (MascotDesign::Design44, false) => {
            include_bytes!("../../assets/mascot/french/peintre-day.png")
        }
        (MascotDesign::Design44, true) => {
            include_bytes!("../../assets/mascot/french/peintre-night.png")
        }
        (MascotDesign::Design45, false) => {
            include_bytes!("../../assets/mascot/french/patissier-day.png")
        }
        (MascotDesign::Design45, true) => {
            include_bytes!("../../assets/mascot/french/patissier-night.png")
        }
        (MascotDesign::Design46, false) => {
            include_bytes!("../../assets/mascot/french/versailles-day.png")
        }
        (MascotDesign::Design46, true) => {
            include_bytes!("../../assets/mascot/french/versailles-night.png")
        }
        (MascotDesign::Design47, false) => {
            include_bytes!("../../assets/mascot/french/parisienne-day.png")
        }
        (MascotDesign::Design47, true) => {
            include_bytes!("../../assets/mascot/french/parisienne-night.png")
        }
        (MascotDesign::Design48, false) => {
            include_bytes!("../../assets/mascot/french/provencale-day.png")
        }
        (MascotDesign::Design48, true) => {
            include_bytes!("../../assets/mascot/french/provencale-night.png")
        }
        (MascotDesign::Design49, false) => {
            include_bytes!("../../assets/mascot/indonesian/silat-day.png")
        }
        (MascotDesign::Design49, true) => {
            include_bytes!("../../assets/mascot/indonesian/silat-night.png")
        }
        (MascotDesign::Design50, false) => {
            include_bytes!("../../assets/mascot/indonesian/dalang-day.png")
        }
        (MascotDesign::Design50, true) => {
            include_bytes!("../../assets/mascot/indonesian/dalang-night.png")
        }
        (MascotDesign::Design51, false) => {
            include_bytes!("../../assets/mascot/indonesian/angklung-day.png")
        }
        (MascotDesign::Design51, true) => {
            include_bytes!("../../assets/mascot/indonesian/angklung-night.png")
        }
        (MascotDesign::Design52, false) => {
            include_bytes!("../../assets/mascot/indonesian/kebaya-day.png")
        }
        (MascotDesign::Design52, true) => {
            include_bytes!("../../assets/mascot/indonesian/kebaya-night.png")
        }
        (MascotDesign::Design53, false) => {
            include_bytes!("../../assets/mascot/indonesian/batik-day.png")
        }
        (MascotDesign::Design53, true) => {
            include_bytes!("../../assets/mascot/indonesian/batik-night.png")
        }
        (MascotDesign::Design54, false) => {
            include_bytes!("../../assets/mascot/indonesian/bali-day.png")
        }
        (MascotDesign::Design54, true) => {
            include_bytes!("../../assets/mascot/indonesian/bali-night.png")
        }
        (MascotDesign::Design55, false) => {
            include_bytes!("../../assets/mascot/lantern-crane/zhaoye-day.png")
        }
        (MascotDesign::Design55, true) => {
            include_bytes!("../../assets/mascot/lantern-crane/zhaoye-night.png")
        }
        (MascotDesign::Design56, false) => {
            include_bytes!("../../assets/mascot/lantern-crane/yunjian-day.png")
        }
        (MascotDesign::Design56, true) => {
            include_bytes!("../../assets/mascot/lantern-crane/yunjian-night.png")
        }
        (MascotDesign::Design57, false) => {
            include_bytes!("../../assets/mascot/lantern-crane/zhaoye-chibi-day.png")
        }
        (MascotDesign::Design57, true) => {
            include_bytes!("../../assets/mascot/lantern-crane/zhaoye-chibi-night.png")
        }
        (MascotDesign::Design58, false) => {
            include_bytes!("../../assets/mascot/lantern-crane/yunjian-chibi-day.png")
        }
        (MascotDesign::Design58, true) => {
            include_bytes!("../../assets/mascot/lantern-crane/yunjian-chibi-night.png")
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
        let now = hanstat::reading_stats::local_now();
        let m = (now.hour() as u16) * 60 + (now.minute() as u16);
        c.set(Some((now_inst, m)));
        m
    });
    let start = s.night_start();
    let end = s.night_end();
    if start == end {
        true
    } else if start < end {
        mins >= start && mins < end
    } else {
        mins >= start || mins < end
    }
}

/// Pick a random [`MascotDesign`] different from `current` for auto-shuffle.
pub fn pick_shuffled_design(current: MascotDesign) -> MascotDesign {
    let all = MascotDesign::ALL;
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize ^ (d.as_secs() as usize))
        .unwrap_or(1);
    let idx = seed % all.len();
    if all[idx] == current {
        all[(idx + 1) % all.len()]
    } else {
        all[idx]
    }
}

/// A picker mixes 1× and 2× sheets. One even scale keeps all their frames the
/// same size without resampling any source pixel at a fractional multiple.
pub(crate) struct PickerLayout {
    dpr: f32,
    scale: u32,
    pub card_width: Pixels,
}

impl PickerLayout {
    pub fn new(dpr: f32, height: f32, label_width: Pixels) -> Self {
        let scale = whole_pixel_scale(height * dpr / FRAME_H as f32, 2);
        let frame_width = (FRAME_W * scale) as f32 / dpr;
        Self {
            dpr,
            scale,
            card_width: px(frame_width.max(f32::from(label_width)) + 18.0),
        }
    }

    pub fn preview(&self, design: MascotDesign, night: bool) -> Div {
        div()
            .flex_none()
            .h(px((FRAME_H * self.scale) as f32 / self.dpr))
            .children(
                preview_image(design, night, self.scale).map(|image| pixel_image(image, self.dpr)),
            )
    }
}

#[derive(gpui::IntoElement)]
struct MascotPreview {
    design: MascotDesign,
    night: bool,
    height: f32,
}

pub fn preview(design: MascotDesign, night: bool, height: f32) -> impl IntoElement {
    MascotPreview {
        design,
        night,
        height,
    }
}

impl gpui::RenderOnce for MascotPreview {
    fn render(self, window: &mut Window, _: &mut gpui::App) -> impl IntoElement {
        let dpr = window.scale_factor();
        let scale = snapped_scale(self.design, self.height * dpr / FRAME_H as f32);
        div().flex_none().children(
            preview_image(self.design, self.night, scale).map(|image| pixel_image(image, dpr)),
        )
    }
}

fn preview_image(design: MascotDesign, night: bool, scale: u32) -> Option<Arc<RenderImage>> {
    type PreviewCache = Mutex<HashMap<(u8, bool, u32), Arc<RenderImage>>>;
    static CACHE: OnceLock<PreviewCache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (design as u8, night, scale);
    if let Ok(g) = cache.lock()
        && let Some(img) = g.get(&key)
    {
        return Some(img.clone());
    }
    let sheet = decode_sheet(design, night)?;
    let render_img = render_frame(&sheet, 0, 0, scale);
    if let Ok(mut g) = cache.lock() {
        g.insert(key, render_img.clone());
    }
    Some(render_img)
}

/// Sprite sheet row bases (each row has 12 frames).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Idle = 0,
    Blink = 1,
    /// Three mouths (rows 2, 3, 4), closed to wide open.
    Talk = 2,
    /// Three mouths (rows 5, 6, 7), arms up.
    Cheer = 5,
    Flute = 8,
}

/// Idle cycle constants shared with Android (`hanstat_reading_core::mascot`).
const FAST_FPS: f64 = core_mascot::FAST_FPS;
/// After 2 quiet minutes, play the flute / meditate for 7 seconds.
const FLUTE_AFTER: f64 = core_mascot::FLUTE_AFTER;
const FLUTE_FOR: f64 = core_mascot::FLUTE_FOR;
/// Bubble stays visible briefly after the voice ends (with mouth closed).
const LINGER: f64 = 1.4;
/// Day/night and design transition hop duration, plus firefly rise duration.
const TURN: f64 = 0.4;
const RISE: f64 = 1.6;
/// Firefly motion rate.
const FLY_FPS: f64 = 8.0;

/// Idle pose `t` seconds into quiet time: `(row, frame, seconds_until_next_change)`.
fn idle_at(t: f64) -> (Row, usize, f64) {
    let (row, frame, next) = core_mascot::idle_at(t);
    let r = if row == core_mascot::ROW_BLINK {
        Row::Blink
    } else {
        Row::Idle
    };
    (r, frame, next)
}

fn is_female(design: MascotDesign) -> bool {
    core_mascot::is_female(design as u8 + 1)
}

fn is_japanese(design: MascotDesign) -> bool {
    core_mascot::is_japanese(design as u8 + 1)
}

fn is_korean(design: MascotDesign) -> bool {
    core_mascot::is_korean(design as u8 + 1)
}

fn is_english(design: MascotDesign) -> bool {
    core_mascot::is_english(design as u8 + 1)
}

fn is_spanish(design: MascotDesign) -> bool {
    core_mascot::is_spanish(design as u8 + 1)
}

fn is_german(design: MascotDesign) -> bool {
    core_mascot::is_german(design as u8 + 1)
}

fn is_french(design: MascotDesign) -> bool {
    core_mascot::is_french(design as u8 + 1)
}

fn is_indonesian(design: MascotDesign) -> bool {
    core_mascot::is_indonesian(design as u8 + 1)
}
fn bundled_line(design: MascotDesign, i: usize) -> (&'static str, &'static [u8]) {
    let (day, night) = match (
        is_japanese(design),
        is_korean(design),
        is_english(design),
        is_spanish(design),
        is_german(design),
        is_french(design),
        is_indonesian(design),
        is_female(design),
    ) {
        (true, _, _, _, _, _, _, true) => (JP_FEMALE_DAY, JP_FEMALE_NIGHT),
        (true, _, _, _, _, _, _, false) => (JP_MALE_DAY, JP_MALE_NIGHT),
        (_, true, _, _, _, _, _, true) => (KR_FEMALE_DAY, KR_FEMALE_NIGHT),
        (_, true, _, _, _, _, _, false) => (KR_MALE_DAY, KR_MALE_NIGHT),
        (_, _, true, _, _, _, _, true) => (EN_FEMALE_DAY, EN_FEMALE_NIGHT),
        (_, _, true, _, _, _, _, false) => (EN_MALE_DAY, EN_MALE_NIGHT),
        (_, _, _, true, _, _, _, true) => (ES_FEMALE_DAY, ES_FEMALE_NIGHT),
        (_, _, _, true, _, _, _, false) => (ES_MALE_DAY, ES_MALE_NIGHT),
        (_, _, _, _, true, _, _, true) => (DE_FEMALE_DAY, DE_FEMALE_NIGHT),
        (_, _, _, _, true, _, _, false) => (DE_MALE_DAY, DE_MALE_NIGHT),
        (_, _, _, _, _, true, _, true) => (FR_FEMALE_DAY, FR_FEMALE_NIGHT),
        (_, _, _, _, _, true, _, false) => (FR_MALE_DAY, FR_MALE_NIGHT),
        (_, _, _, _, _, _, true, true) => (ID_FEMALE_DAY, ID_FEMALE_NIGHT),
        (_, _, _, _, _, _, true, false) => (ID_MALE_DAY, ID_MALE_NIGHT),
        (_, _, _, _, _, _, _, true) => (FEMALE_DAY, FEMALE_NIGHT),
        (_, _, _, _, _, _, _, false) => (MALE_DAY, MALE_NIGHT),
    };
    if let Some(idx) = i.checked_sub(day.len() + night.len())
        && let Some(voice) = core_mascot::exclusive_voice(design.number())
        && let Some(&clip) = exclusive_clips(voice).get(idx)
    {
        return (voice.lines()[idx], clip);
    }
    day.iter().chain(night).nth(i).copied().unwrap_or(day[0])
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SpeechWhy {
    Click,
    Cheer,
    Reminder(hanstat_reading_core::reminders::Kind),
}

struct Speech {
    id: u64,
    text: String,
    since: Instant,
    /// Upper bound on when the voice ends; pulled forward as soon as `voice.done()` is true.
    until: Instant,
    /// Minimum time the bubble stays visible (10 s for reminders even if the clip is shorter or silent).
    min_until: Option<Instant>,
    voice: Option<Arc<MascotVoice>>,
    why: SpeechWhy,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RenderKey {
    row: usize,
    frame: usize,
    up: i32,
    speech_id: u64,
    particle_tick: u64,
    night: bool,
    design: u8,
}

pub struct MascotState {
    loaded_key: Option<(MascotDesign, bool, u32)>,
    sheet: Option<RgbaImage>,
    /// With the season it is for.
    hat: Option<(Season, Arc<RenderImage>)>,
    idle_frames: Vec<Arc<RenderImage>>,
    blink_frames: Option<Vec<Arc<RenderImage>>>,
    talk_rows: Option<[Vec<Arc<RenderImage>>; 3]>,
    cheer_rows: Option<[Vec<Arc<RenderImage>>; 3]>,
    flute_frames: Option<Vec<Arc<RenderImage>>>,
    row: usize,
    pub frame: usize,
    up: i32,
    flies_amount: f32,
    epoch: Instant,
    anim_time: f64,
    quiet_since: Instant,
    quiet_secs: f64,
    speech: Option<Speech>,
    speech_elapsed: f64,
    next_speech_id: u64,
    design_seen: Option<MascotDesign>,
    night_active: Option<bool>,
    turned: Option<Instant>,
    dragging: bool,
    bags: core_mascot::LineBags,
    custom_bag: Vec<String>,
    custom_bag_for: Option<MascotDesign>,
    last_custom: Option<String>,
    seed: u64,
    last_render_key: Option<RenderKey>,
}

impl MascotState {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            loaded_key: None,
            sheet: None,
            hat: None,
            idle_frames: Vec::new(),
            blink_frames: None,
            talk_rows: None,
            cheer_rows: None,
            flute_frames: None,
            row: Row::Idle as usize,
            frame: 0,
            up: 0,
            flies_amount: 0.0,
            epoch: now,
            anim_time: 0.0,
            quiet_since: now,
            quiet_secs: 0.0,
            speech: None,
            speech_elapsed: 0.0,
            next_speech_id: 1,
            design_seen: None,
            night_active: None,
            turned: None,
            dragging: false,
            bags: core_mascot::LineBags::new(std::hash::BuildHasher::hash_one(
                &std::collections::hash_map::RandomState::new(),
                0_u8,
            )),
            custom_bag: Vec::new(),
            custom_bag_for: None,
            last_custom: None,
            seed: 0,
            last_render_key: None,
        }
    }

    pub fn is_cheering(&self) -> bool {
        self.speech
            .as_ref()
            .is_some_and(|s| s.why == SpeechWhy::Cheer)
    }

    /// True when the mascot comes out even if *Show mascot in Reader* is off
    /// (daily goal cheer or break reminder).
    pub fn comes_out(&self) -> bool {
        self.speech
            .as_ref()
            .is_some_and(|s| matches!(s.why, SpeechWhy::Cheer | SpeechWhy::Reminder(_)))
    }

    pub fn is_reminding(&self) -> bool {
        self.speech
            .as_ref()
            .is_some_and(|s| matches!(s.why, SpeechWhy::Reminder(_)))
    }

    pub fn is_speaking(&self) -> bool {
        self.speech.is_some()
    }

    pub fn is_speaking_aloud(&self) -> bool {
        self.speech.as_ref().is_some_and(|s| s.voice.is_some())
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// End an active break reminder early (voice and bubble). Returns true if one was active.
    pub fn dismiss_reminder(&mut self) -> bool {
        if !self.is_reminding() {
            return false;
        }
        if let Some(prev) = self.speech.take()
            && let Some(v) = prev.voice
        {
            v.stop();
        }
        self.last_render_key = None;
        self.quiet_since = Instant::now();
        true
    }

    pub fn set_dragging(&mut self, dragging: bool) {
        if dragging && !self.dragging {
            self.quiet_since = Instant::now();
        }
        self.dragging = dragging;
    }

    /// Stop click speech when the mascot is hidden (e.g., entering Reader with mascot off).
    pub fn hush(&mut self) {
        if let Some(s) = &self.speech
            && !matches!(s.why, SpeechWhy::Cheer | SpeechWhy::Reminder(_))
        {
            if let Some(v) = &s.voice {
                v.stop();
            }
            self.speech = None;
            self.last_render_key = None;
        }
    }

    fn random(&mut self) -> u64 {
        if self.seed == 0 {
            use std::hash::{BuildHasher, Hasher};
            let s = std::collections::hash_map::RandomState::new();
            self.seed = s.build_hasher().finish() | 1;
        }
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }
    fn next_custom_for<'a>(
        &mut self,
        design: MascotDesign,
        custom_lines: &'a [CustomMascotLine],
    ) -> Option<&'a CustomMascotLine> {
        let mine: Vec<&CustomMascotLine> = custom_lines
            .iter()
            .filter(|cl| cl.mascots.is_empty() || cl.mascots.contains(&design))
            .collect();
        if mine.is_empty() || (self.random() >> 33).is_multiple_of(2) {
            return None;
        }
        // Drop any stale ids removed since the bag was built.
        self.custom_bag
            .retain(|id| mine.iter().any(|cl| cl.id == *id));
        if self.custom_bag_for != Some(design) || self.custom_bag.is_empty() {
            let mut bag: Vec<String> = mine.iter().map(|cl| cl.id.clone()).collect();
            for i in (1..bag.len()).rev() {
                let j = (self.random() % (i as u64 + 1)) as usize;
                bag.swap(i, j);
            }
            if bag.len() > 1 && bag.last() == self.last_custom.as_ref() {
                let n = bag.len();
                bag.swap(0, n - 1);
            }
            self.custom_bag = bag;
            self.custom_bag_for = Some(design);
        }
        let id = self.custom_bag.pop()?;
        self.last_custom = Some(id.clone());
        mine.into_iter().find(|cl| cl.id == id)
    }

    fn clear_frames(&mut self, window: &mut Window) {
        self.sheet = None;
        let talk_iter = self.talk_rows.take().into_iter().flatten().flatten();
        let cheer_iter = self.cheer_rows.take().into_iter().flatten().flatten();
        for img in self
            .idle_frames
            .drain(..)
            .chain(self.hat.take().map(|(_, image)| image))
            .chain(self.blink_frames.take().into_iter().flatten())
            .chain(talk_iter)
            .chain(cheer_iter)
            .chain(self.flute_frames.take().into_iter().flatten())
        {
            let _ = window.drop_image(img);
        }
    }

    pub fn ensure_loaded(&mut self, settings: &Settings, window: &mut Window) -> bool {
        let phys_scale = physical_scale(settings, window.scale_factor());
        let night = self.night_active.unwrap_or_else(|| is_night_now(settings));
        let key = (settings.mascot_design, night, phys_scale);
        if self.loaded_key == Some(key) {
            return night;
        }
        self.clear_frames(window);
        self.loaded_key = Some(key);
        let Some(sheet) = decode_sheet(key.0, key.1) else {
            return night;
        };
        // Lazy row decoding: slice only Row 0 (Idle, 12 frames) upfront so first-frame
        // mascot setup is ~9x faster; Rows 1..=8 are sliced on first animation use.
        self.idle_frames = slice_row(&sheet, Row::Idle as u32, phys_scale);
        self.sheet = Some(sheet);
        night
    }

    fn maybe_drop_sheet(&mut self) {
        if self.blink_frames.is_some()
            && self.talk_rows.is_some()
            && self.cheer_rows.is_some()
            && self.flute_frames.is_some()
        {
            self.sheet = None;
        }
    }

    /// Advance animation state to `now`, returning `(visual_changed, next_wait)`.
    pub fn advance(&mut self, settings: &Settings) -> (bool, Duration) {
        let now = Instant::now();
        let dark = is_night_now(settings);
        self.advance_at(now, settings.mascot_design, dark)
    }

    fn advance_at(&mut self, now: Instant, design: MascotDesign, dark: bool) -> (bool, Duration) {
        // 1. Speech completion & post-voice bubble linger.
        if let Some(s) = &mut self.speech {
            if s.voice.as_ref().is_some_and(|v| v.done()) {
                if now < s.until {
                    s.until = now;
                }
                s.voice = None;
            }
            let past_linger = now > s.until + Duration::from_secs_f64(LINGER);
            let past_min = s.min_until.is_none_or(|m| now >= m);
            if past_linger && past_min {
                self.speech = None;
                self.quiet_since = now;
            }
        }

        // 2. Design switch triggers a crisp hop (`TURN`).
        if let Some(prev) = self.design_seen
            && prev != design
        {
            self.turned = Some(now);
            self.quiet_since = now;
        }
        self.design_seen = Some(design);

        // 3. Day/night switch never interrupts speech or dragging; flips mid-hop.
        let night = match self.night_active {
            None => dark,
            Some(n) if n == dark || self.speech.is_some() || self.dragging => n,
            Some(n) => {
                let since = match self.turned {
                    Some(t) if now.saturating_duration_since(t).as_secs_f64() < TURN => t,
                    _ => {
                        self.turned = Some(now);
                        now
                    }
                };
                if now.saturating_duration_since(since).as_secs_f64() < TURN / 2.0 {
                    n
                } else {
                    dark
                }
            }
        };
        self.night_active = Some(night);

        // 4. Evaluate current pose (row, frame, hop height) and ideal wait.
        let quiet = now
            .saturating_duration_since(self.quiet_since)
            .as_secs_f64();
        let fast = 1.0 / FAST_FPS;
        let mut up = 0i32;
        let mut speech_elapsed = 0.0_f64;
        let mut speech_id = 0u64;
        let mut cheering = false;

        let (row, frame, mut wait) = if let Some(s) = &self.speech {
            let t = now.saturating_duration_since(s.since).as_secs_f64();
            speech_elapsed = t;
            speech_id = s.id;
            let is_cheer = s.why == SpeechWhy::Cheer;
            cheering = is_cheer;
            let m = s
                .voice
                .as_ref()
                .and_then(|v| v.level())
                .map_or(0, mouth_for_level);
            let row = if is_cheer {
                Row::Cheer as usize + m
            } else {
                Row::Talk as usize + m
            };
            let frame = (t * FAST_FPS * 0.8) as usize % FRAMES;
            let (hops, high) = if is_cheer { (5.0, 4.0) } else { (1.0, 3.0) };
            let h = t / 0.8;
            let wait = if h < hops {
                up = ((h.fract() * std::f64::consts::PI).sin() * high).round() as i32;
                0.033
            } else {
                // Poll volume levels at ~25 FPS so syllables open/close the mouth cleanly.
                fast * 0.4
            };
            (row, frame, wait)
        } else if quiet > FLUTE_AFTER {
            if quiet > FLUTE_AFTER + FLUTE_FOR {
                self.quiet_since = now;
                let (r, f, w) = idle_at(0.0);
                (r as usize, f, w)
            } else {
                (
                    Row::Flute as usize,
                    (quiet * FAST_FPS * 0.8) as usize % FRAMES,
                    fast,
                )
            }
        } else {
            let (r, f, w) = idle_at(quiet);
            (
                r as usize,
                f,
                w.min((FLUTE_AFTER - quiet).max(0.02)).max(0.02),
            )
        };

        // 5. Turn hop & night firefly fade-in.
        let turned_secs = self.turned.map_or(f64::INFINITY, |t| {
            now.saturating_duration_since(t).as_secs_f64()
        });
        if turned_secs < TURN {
            if self.speech.is_none() {
                up = ((turned_secs / TURN * std::f64::consts::PI).sin() * 4.0).round() as i32;
            }
            wait = wait.min(0.03);
        }
        let flies = if night {
            ((turned_secs - TURN / 2.0) / RISE).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        if night {
            wait = wait.min(1.0 / FLY_FPS);
        }

        let anim_time = now.saturating_duration_since(self.epoch).as_secs_f64();
        let particle_tick = if night {
            (anim_time * FLY_FPS) as u64
        } else if row == Row::Flute as usize || cheering {
            (anim_time * FAST_FPS) as u64
        } else {
            0
        };

        self.row = row;
        self.frame = frame;
        self.up = up;
        self.flies_amount = flies;
        self.anim_time = anim_time;
        self.quiet_secs = quiet;
        self.speech_elapsed = speech_elapsed;

        let key = RenderKey {
            row,
            frame,
            up,
            speech_id,
            particle_tick,
            night,
            design: design as u8,
        };
        let dirty = self.last_render_key != Some(key);
        self.last_render_key = Some(key);

        // Cap sleep at 80 ms so clicks/settings changes respond promptly even while resting
        // (zero GPUI repaints happen when `dirty == false`).
        let sleep = Duration::from_secs_f64(wait.clamp(0.02, 0.08));
        (dirty, sleep)
    }

    pub fn trigger_cheer(
        &mut self,
        text: String,
        secs: f64,
        voice: Option<Arc<MascotVoice>>,
        settings: &Settings,
    ) {
        if let Some(prev) = self.speech.take()
            && let Some(v) = prev.voice
        {
            v.stop();
        }
        let now = Instant::now();
        let id = self.next_speech_id;
        self.next_speech_id = self.next_speech_id.wrapping_add(1).max(1);
        self.speech = Some(Speech {
            id,
            text,
            since: now,
            until: now + Duration::from_secs_f64(secs.max(1.5) + 0.6),
            min_until: None,
            voice,
            why: SpeechWhy::Cheer,
        });
        self.quiet_since = now;
        let _ = self.advance(settings);
    }

    pub fn trigger_reminder(
        &mut self,
        kind: hanstat_reading_core::reminders::Kind,
        text: String,
        secs: f64,
        voice: Option<Arc<MascotVoice>>,
        settings: &Settings,
    ) {
        if let Some(prev) = self.speech.take()
            && let Some(v) = prev.voice
        {
            v.stop();
        }
        let now = Instant::now();
        let id = self.next_speech_id;
        self.next_speech_id = self.next_speech_id.wrapping_add(1).max(1);
        let until = if voice.is_some() {
            now + Duration::from_secs_f64(secs.max(0.4) + 0.6)
        } else {
            now
        };
        let min_until = now + Duration::from_secs(hanstat_reading_core::reminders::DISPLAY_SECS);
        self.speech = Some(Speech {
            id,
            text,
            since: now,
            until,
            min_until: Some(min_until),
            voice,
            why: SpeechWhy::Reminder(kind),
        });
        self.quiet_since = now;
        let _ = self.advance(settings);
    }

    pub fn on_click_for(&mut self, settings: &Settings, custom_lines: &[CustomMascotLine]) {
        if let Some(prev) = self.speech.take()
            && let Some(v) = prev.voice
        {
            v.stop();
        }
        let design = settings.mascot_design;
        let night = self.night_active.unwrap_or_else(|| is_night_now(settings));

        let (text, secs, voice) = if let Some(cl) = self.next_custom_for(design, custom_lines) {
            if cl.voice == "silent" {
                let est = (cl.text.chars().count() as f64 * 0.22).clamp(1.6, 4.0);
                (cl.text.clone(), est, None)
            } else {
                let est = if cl.secs > 0.1 { cl.secs } else { 3.0 };
                (
                    cl.text.clone(),
                    est,
                    Some(play_opus_file_voice(cl.clip_path())),
                )
            }
        } else {
            let idx = self.bags.next_for(design.number(), night);
            let (t, bytes) = bundled_line(design, idx);
            let secs = clip_secs(bytes).clamp(0.4, 6.0);
            (
                t.to_owned(),
                secs,
                Some(play_opus_bytes_voice(bytes.to_vec())),
            )
        };

        let now = Instant::now();
        let id = self.next_speech_id;
        self.next_speech_id = self.next_speech_id.wrapping_add(1).max(1);
        self.speech = Some(Speech {
            id,
            text,
            since: now,
            until: now + Duration::from_secs_f64(secs + 0.6),
            min_until: None,
            voice,
            why: SpeechWhy::Click,
        });
        self.quiet_since = now;
        let _ = self.advance(settings);
    }

    pub fn current_image(&mut self) -> Option<Arc<RenderImage>> {
        let phys_scale = self.loaded_key.map(|k| k.2).unwrap_or(1);
        let row_frames: &[Arc<RenderImage>] = match self.row {
            1 => {
                if self.blink_frames.is_none()
                    && let Some(sheet) = &self.sheet
                {
                    self.blink_frames = Some(slice_row(sheet, Row::Blink as u32, phys_scale));
                    self.maybe_drop_sheet();
                }
                self.blink_frames
                    .as_deref()
                    .filter(|r| !r.is_empty())
                    .unwrap_or(&self.idle_frames)
            }
            2..=4 => {
                let mouth_idx = self.row - Row::Talk as usize;
                if self.talk_rows.is_none()
                    && let Some(sheet) = &self.sheet
                {
                    let rows = [
                        slice_row(sheet, Row::Talk as u32, phys_scale),
                        slice_row(sheet, Row::Talk as u32 + 1, phys_scale),
                        slice_row(sheet, Row::Talk as u32 + 2, phys_scale),
                    ];
                    self.talk_rows = Some(rows);
                    self.maybe_drop_sheet();
                }
                self.talk_rows
                    .as_ref()
                    .and_then(|rows| rows.get(mouth_idx))
                    .map(Vec::as_slice)
                    .filter(|r| !r.is_empty())
                    .unwrap_or(&self.idle_frames)
            }
            5..=7 => {
                let mouth_idx = self.row - Row::Cheer as usize;
                if self.cheer_rows.is_none()
                    && let Some(sheet) = &self.sheet
                {
                    let rows = [
                        slice_row(sheet, Row::Cheer as u32, phys_scale),
                        slice_row(sheet, Row::Cheer as u32 + 1, phys_scale),
                        slice_row(sheet, Row::Cheer as u32 + 2, phys_scale),
                    ];
                    self.cheer_rows = Some(rows);
                    self.maybe_drop_sheet();
                }
                self.cheer_rows
                    .as_ref()
                    .and_then(|rows| rows.get(mouth_idx))
                    .map(Vec::as_slice)
                    .filter(|r| !r.is_empty())
                    .unwrap_or(&self.idle_frames)
            }
            8 => {
                if self.flute_frames.is_none()
                    && let Some(sheet) = &self.sheet
                {
                    self.flute_frames = Some(slice_row(sheet, Row::Flute as u32, phys_scale));
                    self.maybe_drop_sheet();
                }
                self.flute_frames
                    .as_deref()
                    .filter(|r| !r.is_empty())
                    .unwrap_or(&self.idle_frames)
            }
            _ => &self.idle_frames,
        };
        if row_frames.is_empty() {
            None
        } else {
            Some(row_frames[self.frame % row_frames.len()].clone())
        }
    }
}

fn decode_sheet(design: MascotDesign, night: bool) -> Option<RgbaImage> {
    let sheet = image::load_from_memory(sheet_bytes(design, night))
        .ok()?
        .into_rgba8();
    let density = source_density(design);
    let expected = (FRAME_W * density * FRAMES as u32, FRAME_H * density * 9);
    (sheet.dimensions() == expected).then_some(sheet)
}

fn render_frame(sheet: &RgbaImage, row: u32, col: u32, scale: u32) -> Arc<RenderImage> {
    let w = sheet.width() / FRAMES as u32;
    let h = sheet.height() / 9;
    let frame = image::imageops::crop_imm(sheet, col * w, row * h, w, h);
    let width = FRAME_W * scale;
    let height = FRAME_H * scale;
    debug_assert!(width.is_multiple_of(w) && height.is_multiple_of(h));
    let pixels = if width == w {
        frame.to_image()
    } else {
        image::imageops::resize(&*frame, width, height, image::imageops::FilterType::Nearest)
    };
    crate::quote_export::rgba_to_render_image(pixels)
}

fn slice_row(sheet: &RgbaImage, row: u32, scale: u32) -> Vec<Arc<RenderImage>> {
    (0..FRAMES as u32)
        .map(|col| render_frame(sheet, row, col, scale))
        .collect()
}

// GPUI floors origins and ceils extents after multiplying by the display
// scale. Bias by one float step to keep the round trip on the right side
// of each integer boundary, including for non-integral display scales.
fn image_bounds(origin: gpui::Point<Pixels>, w: f32, h: f32, dpr: f32) -> Bounds<Pixels> {
    let origin = origin.map(|p| px(((f32::from(p) * dpr).round() / dpr).next_up()));
    Bounds::new(origin, size(px(w.next_down()), px(h.next_down())))
}

// Layout may round our DIP dimensions. Paint the pre-expanded texture at
// its exact device size regardless of the rounded layout box.
fn pixel_image(image: Arc<RenderImage>, dpr: f32) -> impl IntoElement + Styled {
    let pixels = image.size(0);
    let w = pixels.width.0 as f32 / dpr;
    let h = pixels.height.0 as f32 / dpr;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let bounds = image_bounds(bounds.origin, w, h, dpr);
            let _ = window.paint_image(bounds, Default::default(), image, 0, false);
        },
    )
    .flex_none()
    .w(px(w))
    .h(px(h))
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
        let (settings, hat, reduce_motion, mascot_th, remind_cat, web_mascot_above, has_web_page) = {
            let app = parent_entity.read(cx);
            let in_reader = app.is_reading();
            let mascot_above_settings = app.active_modal == Some(crate::app::ActiveModal::Settings);
            let settings = &app.store.settings;
            app.web.mascot_above.borrow_mut().clear();
            let has_web_page = app.web.page.is_some();
            if !settings.mascot
                || (app.active_modal.is_some() && !mascot_above_settings)
                || (in_reader
                    && !mascot_above_settings
                    && !settings.mascot_in_reader
                    && !self.state.comes_out())
            {
                if has_web_page {
                    let parent_weak = self.parent.clone();
                    return canvas(
                        |_, _, _| (),
                        move |_, (), window, cx| {
                            if let Some(p) = parent_weak.upgrade() {
                                p.update(cx, |app, _| app.sync_mascot_web_holes(window));
                            }
                        },
                    )
                    .absolute()
                    .size_0()
                    .into_any_element();
                }
                return div().into_any_element();
            }
            let mascot_th = if in_reader && !mascot_above_settings {
                let rth = app.effective_reader_theme();
                YeduTheme::for_reader_theme(&rth, app.store.settings.text_scale())
            } else {
                app.theme()
            };
            (
                settings.clone(),
                app.season(),
                app.reduce_motion,
                mascot_th,
                hanstat::reading_stats::with(|st| st.settings.remind_cat),
                app.web.mascot_above.clone(),
                has_web_page,
            )
        };
        match render_mascot_overlay_inner(
            &mut self.state,
            &settings,
            hat,
            reduce_motion,
            remind_cat,
            web_mascot_above,
            has_web_page,
            window,
            &mascot_th,
            self.parent.clone(),
        ) {
            Some(d) => d.into_any_element(),
            None => div().into_any_element(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flight {
    Around,
    Out,
    Past,
}

const FLIES: usize = 11;

fn fly_pos(n: usize, t: f64, flight: Flight) -> ([f32; 2], f32) {
    use std::f64::consts::{PI, TAU};
    const HOMES: [[f64; 2]; FLIES] = [
        [-4.0, 28.0],
        [8.0, 8.0],
        [68.0, 48.0],
        [74.0, 66.0],
        [-8.0, 50.0],
        [62.0, 78.0],
        [72.0, 26.0],
        [18.0, -4.0],
        [2.0, 76.0],
        [48.0, -6.0],
        [-6.0, 68.0],
    ];
    let k = n as f64;
    let p = k * 1.618 * TAU;
    let breath = 0.5 + 0.5 * (t * (1.1 + k * 0.13) + p).sin();
    let (x, y, b) = match flight {
        Flight::Around => {
            let [x, y] = HOMES[n];
            let x = x + (t * (0.35 + k * 0.05) + p).sin() * 5.0;
            let y = y + (t * (0.28 + k * 0.04) + p * 1.3).cos() * 6.0;
            (x, y, breath)
        }
        Flight::Out => {
            let q = (t * 0.3 + k / FLIES as f64).fract();
            let x = 9.0 + p.cos() * (6.0 + q * 40.0) + q * 10.0;
            let y = 44.0 - q * 54.0 + (p * 2.0 + t).sin() * 7.0;
            (x, y, (q * PI).sin())
        }
        Flight::Past => {
            let q = (t * 0.13 + k / FLIES as f64).fract();
            let x = -6.0 + q * 82.0 + (p + t * 0.8).sin() * 5.0;
            let y = 40.0 - (q * PI).sin() * 44.0 + (p * 1.7 + t).cos() * 9.0;
            (x, y, (0.35 + 0.65 * breath) * (q * PI).sin())
        }
    };
    ([x as f32, y as f32], b.clamp(0.0, 1.0) as f32)
}

fn paint_sprite_dot(
    window: &mut Window,
    ox: f32,
    oy: f32,
    sprite_px: f32,
    x: f32,
    y: f32,
    color: Hsla,
) {
    if color.a <= 0.004 {
        return;
    }
    let bounds = Bounds::new(
        point(px(ox + x * sprite_px), px(oy + y * sprite_px)),
        size(px(sprite_px), px(sprite_px)),
    );
    window.paint_quad(fill(bounds, color));
}

fn paint_sprite_stamp(
    window: &mut Window,
    ox: f32,
    oy: f32,
    sprite_px: f32,
    (x, y): (f32, f32),
    rows: &[&str],
    color: Hsla,
) {
    let rx = x.round();
    let ry = y.round();
    for (j, row) in rows.iter().enumerate() {
        for (i, c) in row.bytes().enumerate() {
            if c == b'x' {
                paint_sprite_dot(
                    window,
                    ox,
                    oy,
                    sprite_px,
                    rx + i as f32,
                    ry + j as f32,
                    color,
                );
            }
        }
    }
}

fn paint_fireflies(
    window: &mut Window,
    (ox, oy): (f32, f32),
    sprite_px: f32,
    t: f64,
    flight: Flight,
    amount: f32,
    on_dark: bool,
) {
    let (core_hex, glow_hex) = if on_dark {
        (0xFFFBD0, 0xFFD45E)
    } else {
        (0xB86A00, 0xF2A90E)
    };
    for n in 0..FLIES {
        let ([x, y], b) = fly_pos(n, t, flight);
        let (x, y) = (x.round(), y.round());
        let a = b * amount;
        for j in -3i32..=3 {
            for i in -3i32..=3 {
                let light = match i.abs() + j.abs() {
                    1 => 0.6,
                    2 => 0.24,
                    3 => 0.1,
                    _ => continue,
                };
                paint_sprite_dot(
                    window,
                    ox,
                    oy,
                    sprite_px,
                    x + i as f32,
                    y + j as f32,
                    hex_a(glow_hex, a * light),
                );
            }
        }
        paint_sprite_dot(
            window,
            ox,
            oy,
            sprite_px,
            x,
            y,
            hex_a(core_hex, (0.35 + b).min(1.0) * amount),
        );
    }
}

fn paint_notes(window: &mut Window, ox: f32, oy: f32, sprite_px: f32, t: f64, color: Hsla) {
    const NOTE: [&str; 5] = ["..xx.", "..x.x", "..x..", "xxx..", "xxx.."];
    for n in 0..3 {
        let q = (t * 0.28 + n as f64 / 3.0).fract() as f32;
        if q < 0.86 {
            let x = 8.0 - q * 5.0 + (q * 9.0 + n as f32).sin() * 2.0;
            paint_sprite_stamp(
                window,
                ox,
                oy,
                sprite_px,
                (x, 36.0 - q * 32.0),
                &NOTE,
                color,
            );
        }
    }
}

fn paint_glints(window: &mut Window, ox: f32, oy: f32, sprite_px: f32, t: f64, colors: [Hsla; 3]) {
    const SMALL: [&str; 3] = [".x.", "xxx", ".x."];
    const TINY: [&str; 1] = ["x"];
    for n in 0..4 {
        let q = (t * 0.32 + n as f64 / 4.0).fract() as f32;
        if q < 0.86 {
            let x = 14.0 + (n as f32) * 12.0 + (q * 7.0 + n as f32).sin() * 3.0;
            let y = 55.0 - q * 24.0;
            let rows: &[&str] = if q > 0.18 && q < 0.65 { &SMALL } else { &TINY };
            paint_sprite_stamp(
                window,
                ox,
                oy,
                sprite_px,
                (x, y),
                rows,
                colors[n % colors.len()],
            );
        }
    }
}

fn paint_sparks(window: &mut Window, ox: f32, oy: f32, sprite_px: f32, t: f64, colors: [Hsla; 4]) {
    const SMALL: [&str; 3] = [".x.", "xxx", ".x."];
    const BIG: [&str; 5] = ["..x..", "..x..", "xxxxx", "..x..", "..x.."];
    for n in 0..8 {
        let q = (t * 0.5 + n as f64 * 0.618).fract() as f32;
        if q < 0.85 {
            let a = n as f32 * 2.4;
            let d = 25.0 + q * 5.0;
            let at = (33.0 + a.cos() * d, 36.0 + a.sin() * d);
            let rows: &[&str] = if q > 0.2 && q < 0.6 { &BIG } else { &SMALL };
            paint_sprite_stamp(
                window,
                ox,
                oy,
                sprite_px,
                at,
                rows,
                colors[n % colors.len()],
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_mascot_overlay_inner(
    mascot: &mut MascotState,
    settings: &Settings,
    hat: Option<Season>,
    reduce_motion: bool,
    remind_cat: hanstat_reading_core::reminders::ReminderCat,
    web_mascot_above: crate::web_tab::Above,
    has_web_page: bool,
    window: &mut Window,
    th: &YeduTheme,
    parent: gpui::WeakEntity<crate::app::YeduApp>,
) -> Option<Div> {
    let cheering = mascot.is_cheering();
    let night = mascot.ensure_loaded(settings, window);
    let image = mascot.current_image()?;
    let bubble = mascot
        .speech
        .as_ref()
        .map(|s| (s.id, s.text.clone(), s.why));

    let dpr = window.scale_factor().max(0.5);
    let phys_scale = physical_scale(settings, dpr);
    let sprite_px = phys_scale as f32 / dpr;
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
    let base_top_px = ((top_min + fy.clamp(0.0, 1.0) * room_y) * dpr).round() / dpr;
    let hop_dy = -(mascot.up as f32) * sprite_px;
    let top_px = base_top_px + hop_dy;

    let mut container = div()
        .absolute()
        .left(px(left_px))
        .top(px(top_px))
        .w(px(sprite_w))
        .h(px(sprite_h));

    if let Some((speech_id, text, why)) = bubble {
        let reminder_kind = match why {
            SpeechWhy::Reminder(k) => Some(k),
            _ => None,
        };
        let bubble_w = if reminder_kind.is_some() {
            (estimate_bubble_width(&text) + 66.0).clamp(180.0, 324.0)
        } else {
            estimate_bubble_width(&text)
        };
        let tail_h = 12.0_f32;
        let place_above = top_px
            >= if reminder_kind.is_some() {
                124.0
            } else {
                106.0
            };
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

        let content = if let Some(kind) = reminder_kind {
            let mut row = div().relative().flex().items_center().gap(px(10.0));
            if let Some(icon_img) =
                crate::app::reminders::reminder_icon_image(remind_cat, kind, 56.0, dpr, th.dark)
            {
                row = row.child(
                    img(icon_img)
                        .flex_none()
                        .w(px(56.0))
                        .h(px(56.0))
                        .object_fit(ObjectFit::Contain),
                );
            }
            row.child(div().flex_1().min_w_0().child(text))
        } else {
            div().relative().child(text)
        };

        let mut b = div()
            .id("yedu-mascot-bubble")
            .occlude()
            .absolute()
            .left(px(rel_left))
            .w(px(bubble_w))
            .px(px(15.0))
            .text_size(gpui::rems(12.5 / 16.0))
            .line_height(gpui::rems(18.5 / 16.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(th.text)
            .child(bubble_bg)
            .child(content);

        if reminder_kind.is_some() {
            let p_dismiss = parent.clone();
            b = b.cursor(CursorStyle::PointingHand).on_mouse_down(
                MouseButton::Left,
                move |_, _, cx| {
                    cx.stop_propagation();
                    let _ = p_dismiss.update(cx, |this, cx| {
                        this.dismiss_mascot_reminder(cx);
                    });
                },
            );
        }

        if has_web_page {
            let above = web_mascot_above.clone();
            b = b.child(
                canvas(
                    move |bounds, _, _| above.borrow_mut().push((bounds, 12.0)),
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        }

        if place_above {
            b = b
                .bottom(px(sprite_h + 2.0))
                .pt(px(10.0))
                .pb(px(10.0 + tail_h));
        } else {
            b = b.top(px(sprite_h + 2.0)).pt(px(10.0 + tail_h)).pb(px(10.0));
        }

        container = container.child(b.with_animation(
            ("mascot-bubble", speech_id as usize),
            motion::snappy(reduce_motion),
            |el, t| el.opacity(t),
        ));
    }

    let p_down = parent.clone();
    let p_move = parent.clone();
    let p_up = parent.clone();
    let p_holes = parent;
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
        });

    if has_web_page {
        let above = web_mascot_above;
        sprite_box = sprite_box.child(
            canvas(
                move |bounds, _, _| above.borrow_mut().push((bounds, 12.0)),
                move |_, (), window, cx| {
                    if let Some(p) = p_holes.upgrade() {
                        p.update(cx, |app, _| app.sync_mascot_web_holes(window));
                    }
                },
            )
            .absolute()
            .inset_0(),
        );
    }

    // Night fireflies (囊萤夜读) painted behind the sprite, anchored to the resting position.
    if night && mascot.flies_amount > 0.0 {
        let flies_amount = mascot.flies_amount;
        let anim_time = mascot.anim_time;
        let on_dark = th.dark;
        let flight = match mascot.row {
            r if r == Row::Flute as usize => Flight::Past,
            r if r >= Row::Cheer as usize => Flight::Out,
            _ => Flight::Around,
        };
        let back_fx = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let ox: f32 = bounds.origin.x.into();
                let oy: f32 = f32::from(bounds.origin.y) - hop_dy;
                paint_fireflies(
                    window,
                    (ox, oy),
                    sprite_px,
                    anim_time,
                    flight,
                    flies_amount,
                    on_dark,
                );
            },
        )
        .absolute()
        .inset_0();
        sprite_box = sprite_box.child(back_fx);
    }

    sprite_box = sprite_box.child(pixel_image(image, dpr));

    if let Some(season) = hat {
        let design = settings.mascot_design;
        let (x, y) = season.hat_origin(design.number(), mascot.row as u8, mascot.frame);
        // Physical pixels for each pixel of the sheet.
        let zoom = phys_scale / source_density(design);
        if let Some((_, old)) = mascot.hat.take_if(|(kept, _)| *kept != season) {
            let _ = window.drop_image(old);
        }
        let (_, image) = mascot.hat.get_or_insert_with(|| {
            let (width, height, pixels) = season.hat_art(design.number());
            let art = RgbaImage::from_raw(width as u32, height as u32, pixels).unwrap();
            let image = crate::quote_export::rgba_to_render_image(image::imageops::resize(
                &art,
                width as u32 * zoom,
                height as u32 * zoom,
                image::imageops::FilterType::Nearest,
            ));
            (season, image)
        });
        sprite_box = sprite_box.child(
            pixel_image(image.clone(), dpr)
                .absolute()
                .left(px(x as f32 * zoom as f32 / dpr))
                .top(px(y as f32 * zoom as f32 / dpr)),
        );
    }

    // Daytime flute notes / weapon glints and cheer celebration sparks in front of the sprite.
    let show_flute_fx = mascot.row == Row::Flute as usize && !night;
    let show_cheer_fx = cheering && !night;
    if show_flute_fx || show_cheer_fx {
        let design = settings.mascot_design;
        let quiet_secs = mascot.quiet_secs;
        let speech_elapsed = mascot.speech_elapsed;
        let accent = th.mauve;
        let glint_colors = [th.teal, th.sapphire, th.yellow];
        let spark_colors = [th.red, th.yellow, th.mauve, th.teal];
        let front_fx = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let ox: f32 = bounds.origin.x.into();
                let oy: f32 = f32::from(bounds.origin.y) - hop_dy;
                if show_flute_fx {
                    if core_mascot::is_musical_design(design.number()) {
                        paint_notes(window, ox, oy, sprite_px, quiet_secs, accent);
                    } else {
                        paint_glints(window, ox, oy, sprite_px, quiet_secs, glint_colors);
                    }
                }
                if show_cheer_fx {
                    paint_sparks(window, ox, oy, sprite_px, speech_elapsed, spark_colors);
                }
            },
        )
        .absolute()
        .inset_0();
        sprite_box = sprite_box.child(front_fx);
    }

    Some(container.child(sprite_box))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_levels_map_to_mouth_openings() {
        assert_eq!(mouth_for_level(0.0), 0);
        assert_eq!(mouth_for_level(0.19), 0);
        assert_eq!(mouth_for_level(0.20), 1);
        assert_eq!(mouth_for_level(0.49), 1);
        assert_eq!(mouth_for_level(0.50), 2);
        assert_eq!(mouth_for_level(1.0), 2);

        // 1 second of 1000 Hz PCM: 0.2 s silent, 0.2 s medium (0.3), 0.2 s loud (1.0), rest silent.
        let rate = 1000u32;
        let mut pcm = vec![0.0f32; 1000];
        pcm[200..400].fill(0.3);
        pcm[400..600].fill(1.0);
        let lvls = compute_levels(&pcm, rate);
        assert_eq!(lvls.len(), LEVELS);
        assert_eq!(mouth_for_level(lvls[0]), 0);
        assert_eq!(mouth_for_level(lvls[12]), 1);
        assert_eq!(mouth_for_level(lvls[25]), 2);
        assert_eq!(mouth_for_level(lvls[40]), 0);
    }

    #[test]
    fn idle_cycle_sways_at_5fps_then_blinks_briefly() {
        // 0.0..2.4s: 12 sway frames at 5 FPS
        assert_eq!(idle_at(0.0).0, Row::Idle);
        assert_eq!(idle_at(0.0).1, 0);
        assert_eq!(idle_at(1.0).0, Row::Idle);
        assert_eq!(idle_at(1.0).1, 5);
        assert_eq!(idle_at(2.39).1, 11);
        // Resting on frame 0
        assert_eq!(idle_at(3.0).0, Row::Idle);
        assert_eq!(idle_at(3.0).1, 0);
        // Two 0.16s blinks at 4.2s and 6.7s
        assert_eq!(idle_at(4.25).0, Row::Blink);
        assert_eq!(idle_at(4.25).1, 0);
        assert_eq!(idle_at(4.40).0, Row::Idle);
        assert_eq!(idle_at(6.75).0, Row::Blink);
        assert_eq!(idle_at(6.90).0, Row::Idle);
    }

    #[test]
    fn mouth_follows_voice_volume_and_closes_when_done() {
        let mut st = MascotState::new();
        let t0 = st.epoch;
        let voice = Arc::new(MascotVoice {
            // 50 Hz buckets: 0.0..0.2s quiet, 0.2..0.4s medium, 0.4..0.6s loud
            levels: Mutex::new(Some((Instant::now() - Duration::from_millis(450), {
                let mut v = vec![0.0; 30];
                v[10..20].fill(0.35);
                v[20..30].fill(0.9);
                v
            }))),
            stop: Arc::new(AtomicBool::new(false)),
            done: AtomicBool::new(false),
        });
        st.speech = Some(Speech {
            id: 1,
            text: "加油！".into(),
            since: t0,
            until: t0 + Duration::from_secs(2),
            min_until: None,
            voice: Some(voice.clone()),
            why: SpeechWhy::Click,
        });

        // At elapsed 450 ms inside levels -> loud (0.9) -> Talk mouth 2 (row 4).
        st.advance_at(t0 + Duration::from_millis(50), MascotDesign::Design1, false);
        assert_eq!(st.row, Row::Talk as usize + 2);

        // Switch levels clock to 250 ms -> medium (0.35) -> Talk mouth 1 (row 3).
        voice.levels.lock().unwrap().as_mut().unwrap().0 =
            Instant::now() - Duration::from_millis(250);
        st.advance_at(
            t0 + Duration::from_millis(100),
            MascotDesign::Design1,
            false,
        );
        assert_eq!(st.row, Row::Talk as usize + 1);

        // Voice finishes -> mouth closes immediately (row 2), bubble lingers for LINGER (1.4s).
        voice.done.store(true, Ordering::Relaxed);
        st.advance_at(
            t0 + Duration::from_millis(500),
            MascotDesign::Design1,
            false,
        );
        assert_eq!(st.row, Row::Talk as usize);
        assert!(st.speech.is_some());

        // Past LINGER -> speech ends and mascot returns to idle.
        st.advance_at(
            t0 + Duration::from_millis(2100),
            MascotDesign::Design1,
            false,
        );
        assert!(st.speech.is_none());
        assert_eq!(st.row, Row::Idle as usize);
    }

    #[test]
    fn clip_secs_reads_bundled_opus_durations() {
        assert!((3.0..=5.0).contains(&clip_secs(GOAL_MET_OPUS)));
        for &(text, clip) in MALE_DAY
            .iter()
            .chain(MALE_NIGHT)
            .chain(FEMALE_DAY)
            .chain(FEMALE_NIGHT)
        {
            let s = clip_secs(clip);
            assert!((0.3..=3.2).contains(&s), "{text}: {s}s");
        }
        let base = MALE_DAY.len() + MALE_NIGHT.len();
        for design in MascotDesign::ALL {
            let Some(voice) = core_mascot::exclusive_voice(design.number()) else {
                continue;
            };
            for i in 0..base {
                assert_eq!(
                    bundled_line(design, i),
                    bundled_line(MascotDesign::Design3, i)
                );
            }
            for i in 0..core_mascot::EXCLUSIVE_COUNT {
                let (text, clip) = bundled_line(design, base + i);
                assert_eq!(text, core_mascot::line_text(design.number(), base + i));
                let s = clip_secs(clip);
                assert!((0.3..=5.2).contains(&s), "{text}: {s}s");
                if voice != core_mascot::ExclusiveVoice::WangLin {
                    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("android/app/src/main/res/raw")
                        .join(format!("mascot_{}_{:02}.ogg", voice.stem(), i + 1));
                    assert!(std::fs::read(path).unwrap() == clip);
                }
            }
        }
        assert_eq!(JP_MALE_DAY.len(), MALE_DAY.len());
        assert_eq!(JP_MALE_NIGHT.len(), MALE_NIGHT.len());
        assert_eq!(JP_FEMALE_DAY.len(), FEMALE_DAY.len());
        assert_eq!(JP_FEMALE_NIGHT.len(), FEMALE_NIGHT.len());
        for &(text, clip) in JP_MALE_DAY
            .iter()
            .chain(JP_MALE_NIGHT)
            .chain(JP_FEMALE_DAY)
            .chain(JP_FEMALE_NIGHT)
        {
            let s = clip_secs(clip);
            assert!((0.3..=4.5).contains(&s), "jp {text}: {s}s");
        }
        assert_eq!(bundled_line(MascotDesign::Design12, 0), JP_MALE_DAY[0]);
        assert_eq!(bundled_line(MascotDesign::Design15, 0), JP_FEMALE_DAY[0]);
        assert_eq!(
            bundled_line(MascotDesign::Design18, JP_FEMALE_DAY.len()),
            JP_FEMALE_NIGHT[0]
        );
        assert_eq!(KR_MALE_DAY.len(), MALE_DAY.len());
        assert_eq!(KR_MALE_NIGHT.len(), MALE_NIGHT.len());
        assert_eq!(KR_FEMALE_DAY.len(), FEMALE_DAY.len());
        assert_eq!(KR_FEMALE_NIGHT.len(), FEMALE_NIGHT.len());
        for &(text, clip) in KR_MALE_DAY
            .iter()
            .chain(KR_MALE_NIGHT)
            .chain(KR_FEMALE_DAY)
            .chain(KR_FEMALE_NIGHT)
        {
            let s = clip_secs(clip);
            assert!((0.3..=4.5).contains(&s), "kr {text}: {s}s");
        }
        assert_eq!(bundled_line(MascotDesign::Design19, 0), KR_MALE_DAY[0]);
        assert_eq!(bundled_line(MascotDesign::Design22, 0), KR_FEMALE_DAY[0]);
        assert_eq!(
            bundled_line(MascotDesign::Design24, KR_FEMALE_DAY.len()),
            KR_FEMALE_NIGHT[0]
        );
        assert_eq!(EN_MALE_DAY.len(), MALE_DAY.len());
        assert_eq!(EN_MALE_NIGHT.len(), MALE_NIGHT.len());
        assert_eq!(EN_FEMALE_DAY.len(), FEMALE_DAY.len());
        assert_eq!(EN_FEMALE_NIGHT.len(), FEMALE_NIGHT.len());
        for &(text, clip) in EN_MALE_DAY
            .iter()
            .chain(EN_MALE_NIGHT)
            .chain(EN_FEMALE_DAY)
            .chain(EN_FEMALE_NIGHT)
        {
            let s = clip_secs(clip);
            assert!((0.3..=4.5).contains(&s), "en {text}: {s}s");
        }
        assert_eq!(bundled_line(MascotDesign::Design25, 0), EN_MALE_DAY[0]);
        assert_eq!(bundled_line(MascotDesign::Design28, 0), EN_FEMALE_DAY[0]);
        assert_eq!(
            bundled_line(MascotDesign::Design30, EN_FEMALE_DAY.len()),
            EN_FEMALE_NIGHT[0]
        );
        assert_eq!(ES_MALE_DAY.len(), MALE_DAY.len());
        assert_eq!(ES_MALE_NIGHT.len(), MALE_NIGHT.len());
        assert_eq!(ES_FEMALE_DAY.len(), FEMALE_DAY.len());
        assert_eq!(ES_FEMALE_NIGHT.len(), FEMALE_NIGHT.len());
        for &(text, clip) in ES_MALE_DAY
            .iter()
            .chain(ES_MALE_NIGHT)
            .chain(ES_FEMALE_DAY)
            .chain(ES_FEMALE_NIGHT)
        {
            let s = clip_secs(clip);
            assert!((0.3..=4.5).contains(&s), "es {text}: {s}s");
        }
        assert_eq!(bundled_line(MascotDesign::Design31, 0), ES_MALE_DAY[0]);
        assert_eq!(bundled_line(MascotDesign::Design34, 0), ES_FEMALE_DAY[0]);
        assert_eq!(
            bundled_line(MascotDesign::Design36, ES_FEMALE_DAY.len()),
            ES_FEMALE_NIGHT[0]
        );
        assert_eq!(DE_MALE_DAY.len(), MALE_DAY.len());
        assert_eq!(DE_MALE_NIGHT.len(), MALE_NIGHT.len());
        assert_eq!(DE_FEMALE_DAY.len(), FEMALE_DAY.len());
        assert_eq!(DE_FEMALE_NIGHT.len(), FEMALE_NIGHT.len());
        for &(text, clip) in DE_MALE_DAY
            .iter()
            .chain(DE_MALE_NIGHT)
            .chain(DE_FEMALE_DAY)
            .chain(DE_FEMALE_NIGHT)
        {
            let s = clip_secs(clip);
            assert!((0.3..=4.5).contains(&s), "de {text}: {s}s");
        }
        assert_eq!(bundled_line(MascotDesign::Design37, 0), DE_MALE_DAY[0]);
        assert_eq!(bundled_line(MascotDesign::Design40, 0), DE_FEMALE_DAY[0]);
        assert_eq!(
            bundled_line(MascotDesign::Design42, DE_FEMALE_DAY.len()),
            DE_FEMALE_NIGHT[0]
        );
        assert_eq!(FR_MALE_DAY.len(), MALE_DAY.len());
        assert_eq!(FR_MALE_NIGHT.len(), MALE_NIGHT.len());
        assert_eq!(FR_FEMALE_DAY.len(), FEMALE_DAY.len());
        assert_eq!(FR_FEMALE_NIGHT.len(), FEMALE_NIGHT.len());
        for &(text, clip) in FR_MALE_DAY
            .iter()
            .chain(FR_MALE_NIGHT)
            .chain(FR_FEMALE_DAY)
            .chain(FR_FEMALE_NIGHT)
        {
            let s = clip_secs(clip);
            assert!((0.3..=4.5).contains(&s), "fr {text}: {s}s");
        }
        assert_eq!(bundled_line(MascotDesign::Design43, 0), FR_MALE_DAY[0]);
        assert_eq!(bundled_line(MascotDesign::Design46, 0), FR_FEMALE_DAY[0]);
        assert_eq!(
            bundled_line(MascotDesign::Design48, FR_FEMALE_DAY.len()),
            FR_FEMALE_NIGHT[0]
        );
        assert_eq!(ID_MALE_DAY.len(), MALE_DAY.len());
        assert_eq!(ID_MALE_NIGHT.len(), MALE_NIGHT.len());
        assert_eq!(ID_FEMALE_DAY.len(), FEMALE_DAY.len());
        assert_eq!(ID_FEMALE_NIGHT.len(), FEMALE_NIGHT.len());
        for &(text, clip) in ID_MALE_DAY
            .iter()
            .chain(ID_MALE_NIGHT)
            .chain(ID_FEMALE_DAY)
            .chain(ID_FEMALE_NIGHT)
        {
            let s = clip_secs(clip);
            assert!((0.3..=6.0).contains(&s), "id {text}: {s}s");
        }
        assert_eq!(bundled_line(MascotDesign::Design49, 0), ID_MALE_DAY[0]);
        assert_eq!(bundled_line(MascotDesign::Design52, 0), ID_FEMALE_DAY[0]);
        assert_eq!(
            bundled_line(MascotDesign::Design54, ID_FEMALE_DAY.len()),
            ID_FEMALE_NIGHT[0]
        );
    }

    #[test]
    fn mascot_bounds_survive_gpui_device_rounding() {
        for dpr in [1.0, 1.1, 1.25, 1.35, 1.5, 1.75, 2.0, 2.625] {
            for scale in 1..=16 {
                let w = (FRAME_W * scale) as f32;
                let h = (FRAME_H * scale) as f32;
                let origin = point(px(71.0 / dpr), px(-3.0 / dpr));
                let bounds = image_bounds(origin, w / dpr, h / dpr, dpr);
                assert_eq!((f32::from(bounds.origin.x) * dpr).floor(), 71.0);
                assert_eq!((f32::from(bounds.origin.y) * dpr).floor(), -3.0);
                assert_eq!((f32::from(bounds.size.width) * dpr).ceil(), w);
                assert_eq!((f32::from(bounds.size.height) * dpr).ceil(), h);
            }
        }
    }

    #[test]
    fn picker_cards_fit_every_sheet_at_whole_pixel_scales() {
        for dpr in [1.0, 1.25, 1.5, 1.75, 2.0, 2.625, 3.0] {
            for height in [62.0, 78.0] {
                let picker = PickerLayout::new(dpr, height, px(110.0));
                let available = f32::from(picker.card_width) - 18.0;
                assert!(available >= 110.0);
                assert!(available * dpr + 0.001 >= (FRAME_W * picker.scale) as f32);
                for design in MascotDesign::ALL {
                    assert!(picker.scale.is_multiple_of(source_density(design)));
                }
            }
        }
    }

    #[test]
    fn mascot_pixel_scale_rounds_up_and_preserves_every_texel() {
        for (design, density) in [
            (MascotDesign::Design1, 2),
            (MascotDesign::Design12, 1),
            (MascotDesign::Design49, 2),
            (MascotDesign::Design55, 2),
            (MascotDesign::Design58, 2),
            (MascotDesign::Design59, 2),
            (MascotDesign::Design60, 2),
            (MascotDesign::Design61, 2),
        ] {
            let sheet = decode_sheet(design, false).unwrap();
            for dpr in [1.0, 1.25, 1.5, 1.75, 2.0, 2.625] {
                for step in 1..=6 {
                    let requested = step as f32 * dpr;
                    let scale = snapped_scale(design, requested);
                    assert_eq!(scale % density, 0);
                    assert!(scale as f32 >= requested);
                    assert!(((scale - density) as f32) < requested);
                }
            }
            for (row, col, multiple) in [(0, 0, 1), (8, 11, 2), (5, 4, 3)] {
                let frame = render_frame(&sheet, row, col, multiple * density);
                let w = FRAME_W * density;
                let h = FRAME_H * density;
                let bytes = frame.as_bytes(0).unwrap();
                assert_eq!(bytes.len(), (w * h * multiple * multiple * 4) as usize);
                for (i, pixel) in bytes.as_chunks::<4>().0.iter().enumerate() {
                    let x = i as u32 / multiple % w;
                    let y = i as u32 / (w * multiple * multiple);
                    let [r, g, b, a] = sheet.get_pixel(col * w + x, row * h + y).0;
                    assert_eq!(*pixel, [b, g, r, a]);
                }
            }
        }
    }

    #[test]
    fn mascot_sheets_meet_contributing_rules() {
        for design in MascotDesign::ALL {
            if (2..=11).contains(&design.number()) {
                continue;
            }
            for night in [false, true] {
                let img = image::load_from_memory(sheet_bytes(design, night))
                    .expect("decode sheet")
                    .to_rgba8();
                let density = source_density(design);
                let (w, h) = (FRAME_W * density, FRAME_H * density);
                assert_eq!(img.dimensions(), (w * FRAMES as u32, h * 9));
                if density == 2 {
                    let mode = if night { "night" } else { "day" };
                    let file = format!("mascot_d{}_{mode}.png", design.number());
                    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("android/app/src/main/res/drawable-nodpi")
                        .join(file);
                    assert!(std::fs::read(path).unwrap() == sheet_bytes(design, night));
                }
                for row in 0..9u32 {
                    for col in 0..FRAMES as u32 {
                        let mut opaque = 0usize;
                        for y in 0..h {
                            for x in 0..w {
                                let a = img.get_pixel(col * w + x, row * h + y)[3];
                                assert!(
                                    a == 0 || a == 255,
                                    "{design:?} night={night} non-binary alpha {a}"
                                );
                                if a > 0 {
                                    assert!(
                                        x > 0 && x < w - 1 && y > 0 && y < h - 1,
                                        "{design:?} night={night} cell ({col},{row}) touches border at ({x},{y})"
                                    );
                                    opaque += 1;
                                }
                            }
                        }
                        assert!(
                            opaque > 800 * (density * density) as usize,
                            "{design:?} night={night} cell ({col},{row}) opaque={opaque}"
                        );
                    }
                }
            }
        }
    }
}
