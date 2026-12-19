//! Shared mascot constants, design predicates, built-in dialogue lines,
//! non-repeating line-bag picker, idle/blink/flute timing, night-window logic,
//! and shuffle slider math for desktop (`src/desktop/mascot.rs`) and Android
//! (`Mascot.kt`).

use crate::lang::Lang;

pub const FRAME_W: u32 = 70;
pub const FRAME_H: u32 = 78;
pub const FRAMES: usize = 12;
pub const DESIGNS: u8 = 48;

pub const SCALE_MIN: u8 = 1;
pub const SCALE_MAX: u8 = 5;
pub const SCALE_DEFAULT: u8 = 2;

pub const DAY_MINUTES: u16 = 24 * 60;
pub const DAY_LINES: usize = 21;
pub const NIGHT_LINES: usize = 5;
pub const WANGLIN_COUNT: usize = 5;

pub const ROW_IDLE: u8 = 0;
pub const ROW_BLINK: u8 = 1;
pub const ROW_TALK: u8 = 2;
pub const ROW_CHEER: u8 = 5;
pub const ROW_FLUTE: u8 = 8;

/// Idle cycle: sway once at 5 FPS, then stand and blink twice (0.16 s each).
pub const CYCLE: f64 = 8.0;
pub const SWAY_FPS: f64 = 5.0;
pub const BLINKS: [f64; 2] = [4.2, 6.7];
pub const BLINK: f64 = 0.16;
pub const FAST_FPS: f64 = 10.0;
pub const FLUTE_AFTER: f64 = 120.0;
pub const FLUTE_FOR: f64 = 7.0;

pub const GOAL_MET_TEXT: &str = "宝贝！你好厉害哦！你完成今天的目标啦！";
pub const GOAL_MET_TEXT_JP: &str = "やったね！すごいよ！今日の目標を達成したよ！";
pub const GOAL_MET_TEXT_KR: &str = "해냈어요! 정말 대단해요! 오늘의 목표를 달성했어요!";
pub const GOAL_MET_TEXT_EN: &str = "You did it! Amazing work! You hit today's reading goal!";
pub const GOAL_MET_TEXT_ES: &str = "¡Lo lograste! ¡Qué maravilla! ¡Cumpliste tu meta de hoy!";
pub const GOAL_MET_TEXT_DE: &str = "Geschafft! Großartig gemacht! Du hast dein Tagesziel erreicht!";
pub const GOAL_MET_TEXT_FR: &str =
    "Bravo ! C'est magnifique ! Tu as atteint ton objectif du jour !";

pub const ZH_DAY_LINES: [&str; DAY_LINES] = [
    "加油！",
    "你真棒！",
    "再读一页吧！",
    "坚持就是胜利！",
    "慢慢来，别着急。",
    "今天也要加油哦！",
    "你比昨天更厉害了！",
    "我相信你！",
    "别放弃，你可以的！",
    "你越来越厉害了！",
    "每天进步一点点！",
    "认真读书的你最好看！",
    "累了就休息一下吧。",
    "不认识的字，慢慢学。",
    "哇，太厉害了吧！",
    "有我陪着你呢。",
    "我们一起读书吧！",
    "好样的，继续！",
    "千里之行，始于足下。",
    "熟能生巧，加油哦！",
    "天天就是天天！",
];

pub const ZH_NIGHT_LINES: [&str; NIGHT_LINES] = [
    "今晚夜色真美，正好读书。",
    "萤火虫来陪你读书了！",
    "借着萤火，再读一章吧。",
    "夜里读书，别有一番滋味。",
    "别读太晚，早点休息哦。",
];

pub const WANGLIN_LINES: [&str; WANGLIN_COUNT] = [
    "顺为凡，逆则仙，只在心中一念间。",
    "我辈修士，何惜一战！",
    "不要动，我带你去杀人。",
    "三息内，还留在此地者，斩！",
    "求的是一颗逆心，修的是一根逆骨！",
];

pub const JP_DAY_LINES: [&str; DAY_LINES] = [
    "頑張って！",
    "すごいね！",
    "もう一ページ読もう！",
    "継続は力なり！",
    "焦らず、ゆっくりね。",
    "今日も頑張ろうね！",
    "昨日よりずっと上手になったよ！",
    "信じてるよ！",
    "諦めないで、きっとできるよ！",
    "どんどん上手になってるね！",
    "毎日少しずつ前へ進もう！",
    "真剣に本を読む姿、素敵だよ！",
    "疲れたら少し休んでね。",
    "知らない言葉も、ゆっくり覚えよう。",
    "わあ、本当にすごいね！",
    "そばにいるからね。",
    "一緒に読書しよう！",
    "いい調子、続けていこう！",
    "千里の道も一歩から。",
    "習うより慣れろ、頑張ってね！",
    "今日もいい読書にしようね！",
];

pub const JP_NIGHT_LINES: [&str; NIGHT_LINES] = [
    "今夜は夜空がきれいで、読書にぴったりだね。",
    "蛍も一緒に読書しに来たよ！",
    "蛍の光で、もう一章読もう。",
    "夜の読書は、また格別だね。",
    "夜更かししすぎないで、早めに休んでね。",
];

pub const KR_DAY_LINES: [&str; DAY_LINES] = [
    "화이팅!",
    "정말 대단해요!",
    "한 페이지 더 읽어봐요!",
    "꾸준함이 힘이에요!",
    "천천히, 서두르지 마세요.",
    "오늘도 같이 힘내요!",
    "어제보다 훨씬 잘하고 있어요!",
    "전 당신을 믿어요!",
    "포기하지 마세요, 할 수 있어요!",
    "점점 더 실력이 늘고 있어요!",
    "매일 조금씩 발전하고 있어요!",
    "열심히 책 읽는 모습이 정말 멋져요!",
    "피곤하면 잠깐 쉬어가요.",
    "모르는 단어도 천천히 배워봐요.",
    "와, 정말 멋지네요!",
    "제가 곁에 있을게요.",
    "우리 같이 책 읽어요!",
    "아주 좋아요, 계속 가요!",
    "천 리 길도 한 걸음부터예요.",
    "연습하면 익숙해져요, 힘내요!",
    "오늘도 즐거운 독서 시간 보내요!",
];

pub const KR_NIGHT_LINES: [&str; NIGHT_LINES] = [
    "오늘 밤 달빛이 참 고와서 책 읽기 딱 좋아요.",
    "반딧불이도 같이 책 읽으러 왔어요!",
    "반딧불이 빛 아래서 한 장 더 읽어봐요.",
    "밤에 읽는 책은 또 다른 매력이 있죠.",
    "너무 늦게까지 읽지 말고 일찍 쉬세요.",
];

pub const EN_DAY_LINES: [&str; DAY_LINES] = [
    "You've got this!",
    "You're doing great!",
    "Let's read one more page!",
    "Consistency is key!",
    "Take it slow, no rush.",
    "Let's do our best today too!",
    "You're even better than yesterday!",
    "I believe in you!",
    "Don't give up, you can do it!",
    "You're getting better and better!",
    "A little progress every single day!",
    "You look wonderful when you're focused on a book!",
    "Take a little break if you're tired.",
    "New words take time—learn them gently.",
    "Whoa, that's truly impressive!",
    "I'm right here with you.",
    "Let's read together!",
    "Brilliant! Keep it up!",
    "A journey of a thousand miles begins with a single step.",
    "Practice makes progress—keep going!",
    "Wishing you a lovely reading session today!",
];

pub const EN_NIGHT_LINES: [&str; NIGHT_LINES] = [
    "What a peaceful night—perfect weather for reading.",
    "Even the fireflies came out to read with you!",
    "Let's read one more chapter by firefly light.",
    "Reading at night has its own quiet magic.",
    "Don't stay up too late—get some rest soon.",
];

pub const ES_DAY_LINES: [&str; DAY_LINES] = [
    "¡Tú puedes!",
    "¡Lo estás haciendo genial!",
    "¡Leamos una página más!",
    "¡La constancia es la clave!",
    "Poco a poco, sin prisa.",
    "¡A darlo todo hoy también!",
    "¡Hoy lo haces aún mejor que ayer!",
    "¡Confío en ti!",
    "¡No te rindas, claro que puedes!",
    "¡Cada vez se te da mejor!",
    "¡Un poquito de avance cada día!",
    "¡Qué bien te ves leyendo con tantas ganas!",
    "Si te cansas, descansa un ratito.",
    "Las palabras nuevas se aprenden despacito.",
    "¡Guau, de verdad impresionante!",
    "Aquí estoy contigo.",
    "¡Leamos juntos!",
    "¡Estupendo, sigue así!",
    "Un viaje de mil millas comienza con un solo paso.",
    "La práctica hace al maestro, ¡ánimo!",
    "¡Que disfrutes mucho la lectura de hoy!",
];

pub const ES_NIGHT_LINES: [&str; NIGHT_LINES] = [
    "Qué noche tan tranquila, perfecta para leer.",
    "¡Hasta las luciérnagas vinieron a leer contigo!",
    "Leamos un capítulo más a la luz de las luciérnagas.",
    "Leer de noche tiene una magia especial.",
    "No te desveles demasiado, descansa pronto.",
];

pub const DE_DAY_LINES: [&str; DAY_LINES] = [
    "Du schaffst das!",
    "Das machst du toll!",
    "Lesen wir noch eine Seite!",
    "Dranbleiben lohnt sich!",
    "Ganz in Ruhe, ohne Eile.",
    "Heute geben wir wieder unser Bestes!",
    "Du bist noch besser als gestern!",
    "Ich glaube an dich!",
    "Gib nicht auf, du kannst das!",
    "Du wirst immer besser!",
    "Jeden Tag ein kleiner Fortschritt!",
    "Wie schön du beim Lesen konzentriert bist!",
    "Wenn du müde bist, mach eine kleine Pause.",
    "Neue Wörter lernt man ganz in Ruhe.",
    "Wow, wirklich beeindruckend!",
    "Ich bin direkt bei dir.",
    "Lesen wir zusammen!",
    "Wunderbar, weiter so!",
    "Auch der längste Weg beginnt mit dem ersten Schritt.",
    "Übung macht den Meister, weiter so!",
    "Ich wünsche dir eine schöne Lesezeit heute!",
];

pub const DE_NIGHT_LINES: [&str; NIGHT_LINES] = [
    "Was für eine ruhige Nacht—perfekt zum Lesen.",
    "Sogar die Glühwürmchen lesen mit dir!",
    "Lesen wir im Glühwürmchenlicht noch ein Kapitel.",
    "Nachts zu lesen hat seinen ganz eigenen Zauber.",
    "Lies nicht zu lange, ruh dich bald aus.",
];

pub const FR_DAY_LINES: [&str; DAY_LINES] = [
    "Allez, courage !",
    "Tu te débrouilles super bien !",
    "Allez, encore une page !",
    "La persévérance finit toujours par payer !",
    "Prends ton temps, sans te presser.",
    "Faisons de notre mieux aujourd'hui aussi !",
    "Tu fais encore mieux qu'hier !",
    "Je crois en toi !",
    "Ne lâche rien, tu peux y arriver !",
    "Tu progresses de jour en jour !",
    "Un petit pas en avant chaque jour !",
    "C'est beau de te voir lire avec tant d'attention !",
    "Si la fatigue arrive, fais une petite pause.",
    "Les nouveaux mots s'apprennent doucement.",
    "Waouh, c'est vraiment impressionnant !",
    "Je suis juste là, à tes côtés.",
    "Lisons ensemble !",
    "Super, continue comme ça !",
    "Petit à petit, l'oiseau fait son nid.",
    "C'est en forgeant qu'on devient forgeron !",
    "Je te souhaite une belle lecture aujourd'hui !",
];

pub const FR_NIGHT_LINES: [&str; NIGHT_LINES] = [
    "La nuit est si belle, parfaite pour lire.",
    "Les lucioles sont venues lire avec toi !",
    "À la lueur des lucioles, encore un chapitre.",
    "Lire la nuit a vraiment un charme particulier.",
    "Ne lis pas trop tard, repose-toi bien.",
];

/// Design ids are 1-based (`1..=48`).
pub const fn is_wanglin(design: u8) -> bool {
    design >= 8 && design <= 11
}

pub const fn is_japanese(design: u8) -> bool {
    design >= 12 && design <= 18
}

pub const fn is_korean(design: u8) -> bool {
    design >= 19 && design <= 24
}

pub const fn is_english(design: u8) -> bool {
    design >= 25 && design <= 30
}

pub const fn is_spanish(design: u8) -> bool {
    design >= 31 && design <= 36
}

pub const fn is_german(design: u8) -> bool {
    design >= 37 && design <= 42
}

pub const fn is_french(design: u8) -> bool {
    design >= 43 && design <= 48
}

pub const fn is_female(design: u8) -> bool {
    matches!(
        design,
        2 | 6 | 7 | 15..=18 | 22..=24 | 28..=30 | 34..=36 | 40..=42 | 46..=48
    )
}

/// Canonical short display name for each 1-based mascot design (`1..=48`).
pub const DESIGN_NAMES: [&str; DESIGNS as usize] = [
    // Chinese (1..=11)
    "Flute",
    "Konghou",
    "Sword",
    "Fan",
    "Spear",
    "Guqin",
    "Archer",
    "WL Classic",
    "WL Ascend",
    "WL Demon",
    "WL Purple",
    // Japanese (12..=18)
    "Samurai",
    "Onmyoji",
    "Kabuto",
    "Miko",
    "Sakura",
    "Kitsune",
    "Hinako",
    // Korean (19..=24)
    "Seonbi",
    "Musa",
    "Hwarang",
    "Hwagwan",
    "Dangui",
    "Janggu",
    // English (25..=30)
    "Detective",
    "Knight",
    "Bard",
    "Regency",
    "Wonderland",
    "Oxford",
    // Spanish (31..=36)
    "Caballero",
    "Guitarrista",
    "Navegante",
    "Flamenca",
    "Fallera",
    "Mantilla",
    // German (37..=42)
    "Landsknecht",
    "Komponist",
    "Wanderer",
    "Dirndl",
    "Bollenhut",
    "Märchen",
    // French (43..=48)
    "Mousquetaire",
    "Peintre",
    "Pâtissier",
    "Versailles",
    "Parisienne",
    "Provençale",
];

/// Language group for a 1-based mascot design (`1..=48`).
pub const fn design_lang(design: u8) -> Lang {
    if is_japanese(design) {
        Lang::Ja
    } else if is_korean(design) {
        Lang::Ko
    } else if is_english(design) {
        Lang::En
    } else if is_spanish(design) {
        Lang::Es
    } else if is_german(design) {
        Lang::De
    } else if is_french(design) {
        Lang::Fr
    } else {
        Lang::Zh
    }
}

/// 1-based inclusive `(first, last)` design ID range belonging to `lang`.
pub const fn designs_for_lang(lang: Lang) -> (u8, u8) {
    match lang {
        Lang::Zh => (1, 11),
        Lang::Ja => (12, 18),
        Lang::Ko => (19, 24),
        Lang::En => (25, 30),
        Lang::Es => (31, 36),
        Lang::De => (37, 42),
        Lang::Fr => (43, 48),
    }
}

/// Short display name for a 1-based mascot design (`1..=48`).
pub fn design_name(design: u8) -> &'static str {
    let idx = design.saturating_sub(1) as usize;
    DESIGN_NAMES.get(idx).copied().unwrap_or(DESIGN_NAMES[0])
}

pub fn line_text(design: u8, idx: usize) -> &'static str {
    if is_japanese(design) {
        if idx < DAY_LINES {
            JP_DAY_LINES[idx]
        } else if idx < DAY_LINES + NIGHT_LINES {
            JP_NIGHT_LINES[idx - DAY_LINES]
        } else {
            JP_DAY_LINES[0]
        }
    } else if is_korean(design) {
        if idx < DAY_LINES {
            KR_DAY_LINES[idx]
        } else if idx < DAY_LINES + NIGHT_LINES {
            KR_NIGHT_LINES[idx - DAY_LINES]
        } else {
            KR_DAY_LINES[0]
        }
    } else if is_english(design) {
        if idx < DAY_LINES {
            EN_DAY_LINES[idx]
        } else if idx < DAY_LINES + NIGHT_LINES {
            EN_NIGHT_LINES[idx - DAY_LINES]
        } else {
            EN_DAY_LINES[0]
        }
    } else if is_spanish(design) {
        if idx < DAY_LINES {
            ES_DAY_LINES[idx]
        } else if idx < DAY_LINES + NIGHT_LINES {
            ES_NIGHT_LINES[idx - DAY_LINES]
        } else {
            ES_DAY_LINES[0]
        }
    } else if is_german(design) {
        if idx < DAY_LINES {
            DE_DAY_LINES[idx]
        } else if idx < DAY_LINES + NIGHT_LINES {
            DE_NIGHT_LINES[idx - DAY_LINES]
        } else {
            DE_DAY_LINES[0]
        }
    } else if is_french(design) {
        if idx < DAY_LINES {
            FR_DAY_LINES[idx]
        } else if idx < DAY_LINES + NIGHT_LINES {
            FR_NIGHT_LINES[idx - DAY_LINES]
        } else {
            FR_DAY_LINES[0]
        }
    } else if idx < DAY_LINES {
        ZH_DAY_LINES[idx]
    } else if idx < DAY_LINES + NIGHT_LINES {
        ZH_NIGHT_LINES[idx - DAY_LINES]
    } else if idx < DAY_LINES + NIGHT_LINES + WANGLIN_COUNT {
        WANGLIN_LINES[idx - DAY_LINES - NIGHT_LINES]
    } else {
        ZH_DAY_LINES[0]
    }
}

/// Whether `design` plays a musical instrument during the idle `ROW_FLUTE` animation
/// (floating music notes) vs brandishing a weapon/staff (pixel-art weapon glints).
pub const fn is_musical_design(design: u8) -> bool {
    matches!(design, 1 | 2 | 6 | 15 | 23 | 24 | 32 | 36 | 38)
}

pub fn goal_met_text(design: u8) -> &'static str {
    if is_japanese(design) {
        GOAL_MET_TEXT_JP
    } else if is_korean(design) {
        GOAL_MET_TEXT_KR
    } else if is_english(design) {
        GOAL_MET_TEXT_EN
    } else if is_spanish(design) {
        GOAL_MET_TEXT_ES
    } else if is_german(design) {
        GOAL_MET_TEXT_DE
    } else if is_french(design) {
        GOAL_MET_TEXT_FR
    } else {
        GOAL_MET_TEXT
    }
}

/// Night from `start` to `end` (minutes after midnight), wrapping across
/// midnight when `end <= start` (so equal ends mean night all day).
pub fn is_night(start: u16, end: u16, now_minute: u16) -> bool {
    let s = start % DAY_MINUTES;
    let e = end % DAY_MINUTES;
    let m = now_minute % DAY_MINUTES;
    if s < e {
        m >= s && m < e
    } else {
        m >= s || m < e
    }
}

/// Slider positions for the mascot shuffle interval: `start`, `24..=2 h` by hours,
/// `119..=1 min` by minutes (`1 + 23 + 119 = 143` steps).
pub const SHUFFLE_STEPS: u32 = 1 + 23 + 119;

pub fn shuffle_minutes(step: u32) -> u32 {
    match step {
        0 => 0,
        1..=23 => (25 - step) * 60,
        _ => 143u32.saturating_sub(step).max(1),
    }
}

pub fn shuffle_step(minutes: u32) -> u32 {
    if minutes == 0 {
        return 0;
    }
    (1..SHUFFLE_STEPS)
        .min_by_key(|&s| shuffle_minutes(s).abs_diff(minutes))
        .unwrap_or(1)
}

pub fn shuffle_label(minutes: u32) -> String {
    if minutes == 0 {
        "Only when the app starts".to_owned()
    } else if minutes.is_multiple_of(60) {
        format!("Every {} h", minutes / 60)
    } else {
        format!("Every {minutes} min")
    }
}

/// Idle pose `t` seconds into quiet time: `(row, frame, secs_until_next_change)`.
pub fn idle_at(t: f64) -> (u8, usize, f64) {
    let t = t.rem_euclid(CYCLE);
    let sway = FRAMES as f64 / SWAY_FPS;
    if t < sway {
        let f = (t * SWAY_FPS) as usize;
        let next = (f + 1) as f64 / SWAY_FPS;
        return (ROW_IDLE, f.min(FRAMES - 1), next - t);
    }
    for b in BLINKS {
        if t < b {
            return (ROW_IDLE, 0, b - t);
        }
        if t < b + BLINK {
            return (ROW_BLINK, 0, b + BLINK - t);
        }
    }
    (ROW_IDLE, 0, CYCLE - t)
}

/// Non-repeating 3-bag line selector: each line once per bag in shuffled order,
/// never twice running; at night 50% night line; for Wang Lin ~1/3 exclusive quotes.
#[derive(Clone, Debug)]
pub struct LineBags {
    bags: [Vec<usize>; 3],
    last: Option<usize>,
    seed: u64,
}

impl Default for LineBags {
    fn default() -> Self {
        Self::new(0x9e37_79b9_7f4a_7c15)
    }
}

impl LineBags {
    pub fn new(seed: u64) -> Self {
        Self {
            bags: [Vec::new(), Vec::new(), Vec::new()],
            last: None,
            seed: if seed == 0 {
                0x9e37_79b9_7f4a_7c15
            } else {
                seed
            },
        }
    }

    fn next_rand(&mut self) -> u64 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed = x;
        x
    }

    pub fn next_for(&mut self, design: u8, night: bool) -> usize {
        let (bag, range) = if is_wanglin(design) && self.next_rand().is_multiple_of(3) {
            (
                2,
                DAY_LINES + NIGHT_LINES..DAY_LINES + NIGHT_LINES + WANGLIN_COUNT,
            )
        } else if night && self.next_rand().is_multiple_of(2) {
            (1, DAY_LINES..DAY_LINES + NIGHT_LINES)
        } else {
            (0, 0..DAY_LINES)
        };
        if self.bags[bag].is_empty() {
            let mut items: Vec<usize> = range.collect();
            for i in (1..items.len()).rev() {
                let j = (self.next_rand() as usize) % (i + 1);
                items.swap(i, j);
            }
            if items.last().copied() == self.last && items.len() > 1 {
                let last_idx = items.len() - 1;
                items.swap(0, last_idx);
            }
            self.bags[bag] = items;
        }
        let picked = self.bags[bag].pop().unwrap_or(0);
        self.last = Some(picked);
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_window_and_shuffle_round_trip() {
        assert!(is_night(18 * 60, 6 * 60, 23 * 60));
        assert!(is_night(18 * 60, 6 * 60, 2 * 60));
        assert!(!is_night(18 * 60, 6 * 60, 12 * 60));
        assert!(is_night(0, 0, 12 * 60));
        assert_eq!(shuffle_minutes(0), 0);
        assert_eq!(shuffle_step(0), 0);
        assert_eq!(shuffle_minutes(shuffle_step(120)), 120);
        assert_eq!(shuffle_minutes(shuffle_step(15)), 15);
    }

    #[test]
    fn line_bags_never_repeat_back_to_back() {
        let mut bags = LineBags::new(42);
        let mut prev = None;
        for _ in 0..80 {
            let cur = bags.next_for(9, true);
            assert_ne!(Some(cur), prev);
            prev = Some(cur);
        }
    }

    #[test]
    fn english_designs_route_gender_lines_and_goal_text() {
        for d in 25..=30 {
            assert!(is_english(d));
            assert!(!is_japanese(d));
            assert!(!is_korean(d));
            assert_eq!(is_female(d), d >= 28);
            assert_eq!(line_text(d, 0), EN_DAY_LINES[0]);
            assert_eq!(line_text(d, DAY_LINES), EN_NIGHT_LINES[0]);
            assert_eq!(goal_met_text(d), GOAL_MET_TEXT_EN);
        }
        assert!(!is_english(24));
        assert!(!is_english(31));
    }

    #[test]
    fn spanish_designs_route_gender_lines_and_goal_text() {
        for d in 31..=36 {
            assert!(is_spanish(d));
            assert!(!is_english(d));
            assert!(!is_japanese(d));
            assert!(!is_korean(d));
            assert_eq!(is_female(d), d >= 34);
            assert_eq!(line_text(d, 0), ES_DAY_LINES[0]);
            assert_eq!(line_text(d, DAY_LINES), ES_NIGHT_LINES[0]);
            assert_eq!(goal_met_text(d), GOAL_MET_TEXT_ES);
        }
        assert!(!is_spanish(30));
        assert!(!is_spanish(37));
    }

    #[test]
    fn german_designs_route_gender_lines_and_goal_text() {
        for d in 37..=42 {
            assert!(is_german(d));
            assert!(!is_spanish(d));
            assert!(!is_english(d));
            assert!(!is_japanese(d));
            assert!(!is_korean(d));
            assert_eq!(is_female(d), d >= 40);
            assert_eq!(line_text(d, 0), DE_DAY_LINES[0]);
            assert_eq!(line_text(d, DAY_LINES), DE_NIGHT_LINES[0]);
            assert_eq!(goal_met_text(d), GOAL_MET_TEXT_DE);
        }
        assert!(!is_german(36));
        assert!(!is_german(43));
    }

    #[test]
    fn french_designs_route_gender_lines_and_goal_text() {
        for d in 43..=48 {
            assert!(is_french(d));
            assert!(!is_german(d));
            assert!(!is_spanish(d));
            assert!(!is_english(d));
            assert!(!is_japanese(d));
            assert!(!is_korean(d));
            assert_eq!(is_female(d), d >= 46);
            assert_eq!(line_text(d, 0), FR_DAY_LINES[0]);
            assert_eq!(line_text(d, DAY_LINES), FR_NIGHT_LINES[0]);
            assert_eq!(goal_met_text(d), GOAL_MET_TEXT_FR);
        }
        assert!(!is_french(42));
        assert!(!is_french(49));
    }

    #[test]
    fn language_groups_partition_all_designs() {
        let mut seen = [false; DESIGNS as usize];
        for lang in Lang::ALL {
            let (first, last) = designs_for_lang(lang);
            assert!(first >= 1 && first <= last && last <= DESIGNS);
            for d in first..=last {
                assert_eq!(design_lang(d), lang, "design {d} lang mismatch");
                assert!(!design_name(d).is_empty(), "design {d} missing name");
                let slot = &mut seen[(d - 1) as usize];
                assert!(!*slot, "design {d} appears in multiple language groups");
                *slot = true;
            }
        }
        assert!(
            seen.into_iter().all(|s| s),
            "every design must belong to a language group"
        );
    }
}
