//! Shared mascot constants, design predicates, built-in dialogue lines,
//! non-repeating line-bag picker, idle/blink/flute timing, night-window logic,
//! and shuffle slider math for desktop (`src/desktop/mascot.rs`) and Android
//! (`Mascot.kt`).

pub const FRAME_W: u32 = 70;
pub const FRAME_H: u32 = 78;
pub const FRAMES: usize = 12;
pub const DESIGNS: u8 = 24;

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

/// Design ids are 1-based (`1..=24`).
pub const fn is_wanglin(design: u8) -> bool {
    design >= 8 && design <= 11
}

pub const fn is_japanese(design: u8) -> bool {
    design >= 12 && design <= 18
}

pub const fn is_korean(design: u8) -> bool {
    design >= 19 && design <= 24
}

pub const fn is_female(design: u8) -> bool {
    matches!(design, 2 | 6 | 7 | 15..=18 | 22..=24)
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

pub fn goal_met_text(design: u8) -> &'static str {
    if is_japanese(design) {
        GOAL_MET_TEXT_JP
    } else if is_korean(design) {
        GOAL_MET_TEXT_KR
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
}
