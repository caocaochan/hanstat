//! Shared mascot constants, design predicates, built-in dialogue lines,
//! non-repeating line-bag picker, idle/blink/flute timing, night-window logic,
//! and shuffle slider math for desktop (`src/desktop/mascot.rs`) and Android
//! (`Mascot.kt`).

use crate::lang::Lang;

pub const FRAME_W: u32 = 70;
pub const FRAME_H: u32 = 78;
pub const FRAMES: usize = 12;
pub const DESIGNS: u8 = 61;

pub const SCALE_MIN: u8 = 1;
pub const SCALE_MAX: u8 = 5;
pub const SCALE_DEFAULT: u8 = 2;

pub const DAY_MINUTES: u16 = 24 * 60;
pub const DAY_LINES: usize = 21;
pub const NIGHT_LINES: usize = 5;
pub const EXCLUSIVE_COUNT: usize = 5;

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
pub const GOAL_MET_TEXT_ID: &str =
    "Hebat! Luar biasa! Kamu berhasil mencapai target membaca hari ini!";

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

pub const WANGLIN_LINES: [&str; EXCLUSIVE_COUNT] = [
    "顺为凡，逆则仙，只在心中一念间。",
    "我辈修士，何惜一战！",
    "不要动，我带你去杀人。",
    "三息内，还留在此地者，斩！",
    "求的是一颗逆心，修的是一根逆骨！",
];

// Short Mandarin dialogue from 天官赐福, with punctuation for speech.
// Both outfits of each character use the same recordings.
pub const ZHAOYE_LINES: [&str; EXCLUSIVE_COUNT] = [
    "殿下，信我。",
    "我永远是你最忠诚的信徒。",
    "为你战死，是我至高无上的荣耀。",
    "天下无不散之宴席，但我永远不会离开你。",
    "我有一个心爱之人，还在这世上。",
];
pub const YUNJIAN_LINES: [&str; EXCLUSIVE_COUNT] = [
    "身在无间，心在桃源。",
    "我要拯救苍生！",
    "三郎，不如你先放我下来吧。",
    "若真如此，那么，就是天错，我对。",
    "我尽力了，你们看看可还行？",
];

// Short excerpts from 魔道祖师 and 陈情令. Sources in assets/mascot/flute-guqin.
pub const WUXIAN_LINES: [&str; EXCLUSIVE_COUNT] = [
    "蓝湛，看我，快看我！",
    "天子笑，分你一坛，当做没看见我行不行？",
    "是非在己，毁誉由人，得失不论。",
    "管他熙熙攘攘阳关道，偏要那一条独木桥走到黑！",
    "你特别好，我喜欢你。",
];
pub const WANGJI_LINES: [&str; EXCLUSIVE_COUNT] = [
    "云深不知处禁酒。",
    "未知全貌，不予置评。",
    "魏婴，跟我回姑苏。",
    "我想带一人回云深不知处，带回去，藏起来。",
    "我有悔，不夜天，没有和你在一起。",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExclusiveVoice {
    Wuxian,
    Wangji,
    WangLin,
    Zhaoye,
    Yunjian,
}

impl ExclusiveVoice {
    pub fn lines(self) -> &'static [&'static str; EXCLUSIVE_COUNT] {
        match self {
            Self::Wuxian => &WUXIAN_LINES,
            Self::Wangji => &WANGJI_LINES,
            Self::WangLin => &WANGLIN_LINES,
            Self::Zhaoye => &ZHAOYE_LINES,
            Self::Yunjian => &YUNJIAN_LINES,
        }
    }

    pub fn stem(self) -> &'static str {
        match self {
            Self::Wuxian => "wuxian",
            Self::Wangji => "wangji",
            Self::WangLin => "wanglin",
            Self::Zhaoye => "zhaoye",
            Self::Yunjian => "yunjian",
        }
    }
}

pub const fn exclusive_voice(design: u8) -> Option<ExclusiveVoice> {
    match design {
        1 | 60 => Some(ExclusiveVoice::Wuxian),
        59 | 61 => Some(ExclusiveVoice::Wangji),
        55 | 57 => Some(ExclusiveVoice::Zhaoye),
        56 | 58 => Some(ExclusiveVoice::Yunjian),
        _ if is_wanglin(design) => Some(ExclusiveVoice::WangLin),
        _ => None,
    }
}

/// Source pixels per axis in one unit of the common 70×78 layout.
pub const fn source_density(design: u8) -> u8 {
    match design {
        1 | 49..=61 => 2,
        _ => 1,
    }
}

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

pub const ID_DAY_LINES: [&str; DAY_LINES] = [
    "Selamat pagi! Satu halaman lagi sebelum kopi dingin.",
    "Pelan-pelan saja, yang penting setiap kalimat terasa.",
    "Hari yang cerah untuk menambah kosakata baru.",
    "Yuk lanjutkan bab yang kemarin sempat terhenti!",
    "Satu paragraf lagi, siapa tahu ada kata favorit baru.",
    "Membaca sebentar setiap hari jauh lebih ampuh daripada sekaligus.",
    "Kalau ada kata asing, ketuk saja—tidak perlu menebak sendiri.",
    "Semangat! Progresmu hari ini sudah mulai terasa.",
    "Ceritanya makin seru, jangan sampai ketinggalan!",
    "Tarik napas dulu, lalu nikmati halaman berikutnya.",
    "Kata demi kata, lama-lama jadi bukit.",
    "Asyik juga ya, membaca sambil santai begini.",
    "Wah, sudah sejauh ini membacanya—keren!",
    "Jangan lupa istirahat ya kalau mata sudah lelah.",
    "Sedikit demi sedikit, besok pasti masih ingat.",
    "Tutup hari dengan beberapa halaman yang menyenangkan.",
    "Kalau sudah lelah, tandai halamannya—nanti kita lanjut lagi.",
    "Suasana tenang membuat setiap kalimat terasa lebih dekat.",
    "Satu bab lagi, yuk!",
    "Hebat, masih sempat menyisihkan waktu membaca hari ini.",
    "Pelan saja, tidak ada yang mengejar.",
];

pub const ID_NIGHT_LINES: [&str; NIGHT_LINES] = [
    "Selamat malam. Waktu yang tenang untuk membaca pelan-pelan.",
    "Lampu temaram dan satu bab lagi sebelum tidur.",
    "Malam ini cocok untuk cerita yang ringan dan hangat.",
    "Sunyi malam begini enak sekali untuk meresapi bacaan.",
    "Semoga bacaan malam ini membawa mimpi indah.",
];

/// Design ids are 1-based.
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

pub const fn is_indonesian(design: u8) -> bool {
    design >= 49 && design <= 54
}

pub const fn is_female(design: u8) -> bool {
    matches!(
        design,
        2 | 6 | 7 | 15..=18 | 22..=24 | 28..=30 | 34..=36 | 40..=42 | 46..=48 | 52..=54
    )
}

/// Canonical short display name for each 1-based mascot design.
pub const DESIGN_NAMES: [&str; DESIGNS as usize] = [
    // Chinese (1..=11)
    "WWX Chibi",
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
    // Indonesian (49..=54)
    "Silat",
    "Dalang",
    "Angklung",
    "Kebaya",
    "Batik",
    "Bali",
    // Chinese additions keep the earlier saved and synced IDs intact.
    "Hua Cheng",
    "Xie Lian",
    "Hua Cheng Chibi",
    "Xie Lian Chibi",
    "LWJ Chibi",
    "Wei Wuxian",
    "Lan Wangji",
];

/// Language group for a 1-based mascot design.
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
    } else if is_indonesian(design) {
        Lang::Id
    } else {
        Lang::Zh
    }
}

/// Keep the chibi pair together without renumbering saved and synced designs.
pub fn designs_for_lang(lang: Lang) -> impl Iterator<Item = u8> {
    [1, 59]
        .into_iter()
        .chain(2..=58)
        .chain(60..=DESIGNS)
        .filter(move |&d| design_lang(d) == lang)
}

/// Short display name for a 1-based mascot design.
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
    } else if is_indonesian(design) {
        if idx < DAY_LINES {
            ID_DAY_LINES[idx]
        } else if idx < DAY_LINES + NIGHT_LINES {
            ID_NIGHT_LINES[idx - DAY_LINES]
        } else {
            ID_DAY_LINES[0]
        }
    } else if idx < DAY_LINES {
        ZH_DAY_LINES[idx]
    } else if idx < DAY_LINES + NIGHT_LINES {
        ZH_NIGHT_LINES[idx - DAY_LINES]
    } else {
        exclusive_voice(design)
            .and_then(|voice| voice.lines().get(idx - DAY_LINES - NIGHT_LINES))
            .copied()
            .unwrap_or(ZH_DAY_LINES[0])
    }
}

/// Whether `design` plays a musical instrument during the idle `ROW_FLUTE` animation
/// (floating music notes) vs brandishing a weapon/staff (pixel-art weapon glints).
pub const fn is_musical_design(design: u8) -> bool {
    matches!(
        design,
        1 | 2 | 6 | 15 | 23 | 24 | 32 | 36 | 38 | 51 | 59..=61
    )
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
    } else if is_indonesian(design) {
        GOAL_MET_TEXT_ID
    } else {
        GOAL_MET_TEXT
    }
}

/// Which kind of Review finish line the mascot should speak.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewMood {
    DoneToday,
    Strong,
    Tough,
    NewMedal,
    StreakMilestone,
    PracticeOrDeck,
}

/// Picks the Review finish mood from the round's outcome.
pub fn review_mood(
    cards: u32,
    remembered: u32,
    practice_or_deck: bool,
    has_new_medal: bool,
    streak: u32,
) -> ReviewMood {
    if has_new_medal {
        return ReviewMood::NewMedal;
    }
    if matches!(streak, 7 | 30 | 100 | 365) && cards > 0 && !practice_or_deck {
        return ReviewMood::StreakMilestone;
    }
    if practice_or_deck {
        return ReviewMood::PracticeOrDeck;
    }
    if cards >= 5 && remembered.saturating_mul(10) >= cards.saturating_mul(9) {
        return ReviewMood::Strong;
    }
    if cards >= 3 && remembered.saturating_mul(10) < cards.saturating_mul(7) {
        return ReviewMood::Tough;
    }
    ReviewMood::DoneToday
}

struct ReviewVoice {
    done_today: [&'static str; 3],
    strong: [&'static str; 2],
    tough: [&'static str; 2],
    new_medal: &'static str,
    streak: &'static str,
    practice: &'static str,
}

const REVIEW_EN: ReviewVoice = ReviewVoice {
    done_today: [
        "All caught up! See you in your book.",
        "That's today's stack cleared. Nice work!",
        "Every card done for today.",
    ],
    strong: ["Sharp memory today!", "Those words are really sticking."],
    tough: [
        "Tricky batch—forgetting is part of learning them.",
        "Tough cards today, and you saw them through.",
    ],
    new_medal: "A new medal for the shelf!",
    streak: "Look at that streak—steady every day.",
    practice: "Good practice round!",
};

const REVIEW_ZH: ReviewVoice = ReviewVoice {
    done_today: [
        "今天的卡片都复习完啦，回去看书吧！",
        "今天的卡片全清完啦，真棒！",
        "今天的复习全部完成咯！",
    ],
    strong: ["今天记性真好！", "这些词真的都记牢啦！"],
    tough: [
        "这一组有点难，忘了也是记住的过程哦。",
        "今天卡片不容易，你都坚持下来了！",
    ],
    new_medal: "书架上又多了一枚新勋章！",
    streak: "看这连续打卡，每天都很稳呢！",
    practice: "这轮练习很不错哦！",
};

const REVIEW_WANGLIN: ReviewVoice = ReviewVoice {
    done_today: [
        "今日功课已毕，回去继续读卷吧。",
        "今日所温，尽数了结。",
        "案头卡片已清，去吧。",
    ],
    strong: ["今日记性甚佳，过目不忘。", "这些字词，已入你心。"],
    tough: [
        "难记之词，忘了便再斩一回。",
        "今日这一关不易，你倒撑过来了。",
    ],
    new_medal: "又得一枚勋章，不负此行。",
    streak: "日复一日，道心稳固。",
    practice: "此番演练尚可。",
};

const REVIEW_JP: ReviewVoice = ReviewVoice {
    done_today: [
        "今日の分は全部終わったよ！本の続きを読もう。",
        "今日のカード、きれいに片付いたね！すごいよ！",
        "今日の復習、ぜんぶ完了だね。",
    ],
    strong: [
        "今日は記憶が冴えてるね！",
        "言葉がしっかり身についてきてるよ。",
    ],
    tough: [
        "難しいのが多かったね。忘れるのも覚えるうちだよ。",
        "手強いカードばかりだったけど、最後までやりきったね。",
    ],
    new_medal: "棚に新しいメダルが増えたよ！",
    streak: "この連続記録、毎日コツコツすごいね。",
    practice: "いい練習だったね！",
};

const REVIEW_KR: ReviewVoice = ReviewVoice {
    done_today: [
        "오늘 복습은 다 끝났어요! 이제 다시 책으로 돌아가요.",
        "오늘 카드도 깔끔하게 다 마쳤어요. 정말 잘했어요!",
        "오늘 할 카드는 모두 끝났어요.",
    ],
    strong: [
        "오늘 기억력이 아주 또렷하네요!",
        "단어들이 정말 잘 자리 잡고 있어요.",
    ],
    tough: [
        "까다로운 묶음이었어요. 잊어버리는 것도 배우는 과정이에요.",
        "오늘은 어려운 카드가 많았는데 끝까지 해냈어요.",
    ],
    new_medal: "선반에 새 메달이 하나 더 늘었어요!",
    streak: "이 연속 기록 좀 보세요—매일 꾸준히 대단해요.",
    practice: "알찬 연습이었어요!",
};

const REVIEW_ES: ReviewVoice = ReviewVoice {
    done_today: [
        "¡Todo al día! Nos vemos en tu libro.",
        "Terminaste la pila de hoy. ¡Buen trabajo!",
        "Todas las tarjetas de hoy están listas.",
    ],
    strong: [
        "¡Qué memoria tan aguda hoy!",
        "Esas palabras de verdad se están quedando.",
    ],
    tough: [
        "Tanda difícil—olvidar también es parte de aprenderlas.",
        "Tarjetas duras hoy, y las sacaste adelante.",
    ],
    new_medal: "¡Una nueva medalla para la estantería!",
    streak: "Mira esa racha—constancia cada día.",
    practice: "¡Buena ronda de práctica!",
};

const REVIEW_DE: ReviewVoice = ReviewVoice {
    done_today: [
        "Alles geschafft! Bis gleich in deinem Buch.",
        "Der Stapel für heute ist durch. Stark gemacht!",
        "Alle Karten für heute sind erledigt.",
    ],
    strong: [
        "Heute sitzt das Gedächtnis richtig gut!",
        "Diese Wörter bleiben wirklich hängen.",
    ],
    tough: [
        "Knifflige Runde – Vergessen gehört zum Lernen dazu.",
        "Schwere Karten heute, und du hast durchgehalten.",
    ],
    new_medal: "Eine neue Medaille fürs Regal!",
    streak: "Schau dir diese Serie an – jeden Tag dran.",
    practice: "Gute Übungsrunde!",
};

const REVIEW_FR: ReviewVoice = ReviewVoice {
    done_today: [
        "Tout est à jour ! On se retrouve dans ton livre.",
        "La pile du jour est terminée. Bravo !",
        "Toutes les cartes du jour sont faites.",
    ],
    strong: [
        "Quelle mémoire vive aujourd'hui !",
        "Ces mots s'ancrent vraiment bien.",
    ],
    tough: [
        "Série corsée — oublier fait aussi partie de l'apprentissage.",
        "Des cartes difficiles aujourd'hui, et tu es allé jusqu'au bout.",
    ],
    new_medal: "Une nouvelle médaille pour l'étagère !",
    streak: "Regarde cette série — régulier jour après jour.",
    practice: "Bonne séance d'entraînement !",
};

const REVIEW_ID: ReviewVoice = ReviewVoice {
    done_today: [
        "Semua selesai! Sampai jumpa di bukumu.",
        "Tumpukan kartu hari ini tuntas. Kerja bagus!",
        "Semua kartu hari ini sudah beres.",
    ],
    strong: [
        "Ingatanmu tajam sekali hari ini!",
        "Kata-kata itu benar-benar mulai melekat.",
    ],
    tough: [
        "Set yang menantang—lupa juga bagian dari belajar.",
        "Kartu hari ini cukup berat, tapi kamu menyelesaikannya.",
    ],
    new_medal: "Satu medali baru untuk rakmu!",
    streak: "Lihat rentetan harimu—konsisten setiap hari.",
    practice: "Sesi latihan yang mantap!",
};

/// Returns a Review finish speech line matching the mascot's design and language.
pub fn review_finish_text(design: u8, mood: ReviewMood, seed: u64) -> &'static str {
    let voice = if is_wanglin(design) {
        &REVIEW_WANGLIN
    } else if is_japanese(design) {
        &REVIEW_JP
    } else if is_korean(design) {
        &REVIEW_KR
    } else if is_english(design) {
        &REVIEW_EN
    } else if is_spanish(design) {
        &REVIEW_ES
    } else if is_german(design) {
        &REVIEW_DE
    } else if is_french(design) {
        &REVIEW_FR
    } else if is_indonesian(design) {
        &REVIEW_ID
    } else {
        &REVIEW_ZH
    };
    let idx = seed as usize;
    match mood {
        ReviewMood::DoneToday => voice.done_today[idx % voice.done_today.len()],
        ReviewMood::Strong => voice.strong[idx % voice.strong.len()],
        ReviewMood::Tough => voice.tough[idx % voice.tough.len()],
        ReviewMood::NewMedal => voice.new_medal,
        ReviewMood::StreakMilestone => voice.streak,
        ReviewMood::PracticeOrDeck => voice.practice,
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

/// Shuffle each category independently. Characters with exclusive lines
/// use them on one tap in three, with the usual day/night mix otherwise.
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
        let exclusive = exclusive_voice(design).is_some() && self.next_rand().is_multiple_of(3);
        let (bag, range) = if exclusive {
            (
                2,
                DAY_LINES + NIGHT_LINES..DAY_LINES + NIGHT_LINES + EXCLUSIVE_COUNT,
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
    fn indonesian_designs_route_gender_lines_and_goal_text() {
        for d in 49..=54 {
            assert!(is_indonesian(d));
            assert!(!is_french(d));
            assert!(!is_german(d));
            assert!(!is_spanish(d));
            assert!(!is_english(d));
            assert!(!is_japanese(d));
            assert!(!is_korean(d));
            assert_eq!(is_female(d), d >= 52);
            assert_eq!(is_musical_design(d), d == 51);
            assert_eq!(line_text(d, 0), ID_DAY_LINES[0]);
            assert_eq!(line_text(d, DAY_LINES), ID_NIGHT_LINES[0]);
            assert_eq!(goal_met_text(d), GOAL_MET_TEXT_ID);
        }
        assert!(!is_indonesian(48));
        assert!(!is_indonesian(55));
    }

    #[test]
    fn lantern_and_crane_names_keep_saved_ids_and_clip_stems() {
        for (id, name, stem) in [
            (55, "Hua Cheng", "zhaoye"),
            (56, "Xie Lian", "yunjian"),
            (57, "Hua Cheng Chibi", "zhaoye"),
            (58, "Xie Lian Chibi", "yunjian"),
        ] {
            assert_eq!(design_name(id), name);
            assert_eq!(exclusive_voice(id).unwrap().stem(), stem);
        }
    }

    #[test]
    fn exclusive_pairs_keep_the_chinese_voice_and_their_own_quotes() {
        for (d, lines) in [
            (1, WUXIAN_LINES),
            (59, WANGJI_LINES),
            (60, WUXIAN_LINES),
            (61, WANGJI_LINES),
            (55, ZHAOYE_LINES),
            (56, YUNJIAN_LINES),
            (57, ZHAOYE_LINES),
            (58, YUNJIAN_LINES),
        ] {
            assert_eq!(design_lang(d), Lang::Zh);
            assert!(!is_female(d));
            assert_eq!(source_density(d), 2);
            let mut bags = LineBags::new(834);
            let mut seen = [false; DAY_LINES + NIGHT_LINES + EXCLUSIVE_COUNT];
            for _ in 0..500 {
                let idx = bags.next_for(d, true);
                seen[idx] = true;
                let expected = if idx < DAY_LINES + NIGHT_LINES {
                    line_text(3, idx)
                } else {
                    lines[idx - DAY_LINES - NIGHT_LINES]
                };
                assert_eq!(line_text(d, idx), expected);
            }
            assert!(seen.into_iter().all(|s| s));
        }
        assert_eq!(line_text(3, 26), ZH_DAY_LINES[0]);
        assert_eq!(line_text(8, 26), WANGLIN_LINES[0]);
        assert_eq!(
            designs_for_lang(Lang::Zh).collect::<Vec<_>>(),
            [
                1, 59, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 55, 56, 57, 58, 60, 61
            ]
        );
        for d in [1, 59, 60, 61] {
            assert!(is_musical_design(d));
        }
    }

    #[test]
    fn language_groups_partition_all_designs() {
        let mut seen = [false; DESIGNS as usize];
        for lang in Lang::ALL {
            for d in designs_for_lang(lang) {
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
