//! Writing-style difficulty: how hard a Chinese book's prose is to read for
//! a learner who knows its words — sentence structure, written or classical
//! register, rhetoric and description, how much a reader must infer. The
//! share of words known ([`crate::anki`]) misses this: two books with the
//! same coverage can read very differently.
//!
//! **How.** A local language model, Qwen3.5-4B ([`models::STYLE_LLM`]), run by
//! llama.cpp's server ([`models::LLAMA_CPP`]) on the GPU (Vulkan or Metal)
//! or the CPU, rates four samples of [`SAMPLE_HAN`] Chinese characters taken
//! at 30, 45, 60 and 75% of the book's body text ([`samples`]) on a scale
//! of 1 to 9, with five short example passages for levels 1, 3, 5, 7 and 9
//! and the instruction to assume every word is known. Each sample is asked
//! five questions (overall, syntax, register, rhetoric, narrative); an
//! answer counts as the expected value of the digit from the model's
//! probabilities, not the digit itself. A sample's rating is the mean of its
//! answers, a book's the mean of its samples. Chapters are not used: a
//! section is 600 or 40,000 characters depending on how the book was made.
//!
//! **Measured** on 20 novels (2026-11-17), against the first prompt tried
//! (one question, which asked to "ignore vocabulary" and described only the
//! odd levels): the agreement between samples of one book (ICC) went from
//! 0.41 to 0.57 for one sample, 0.84 for the mean of four; the rating's
//! correlation with the share known is −0.54, and what it adds beyond that
//! share repeats between the two halves of a book's samples (r = 0.62; 0.13
//! with the first prompt). Books' ratings ran from 5.4 to 6.6. It agreed
//! with a reader on the three pairs checked, one of which the share known
//! puts the other way round. Ratings are kept in `style.json` by History id.
//!
//! Traditional books are rated in Simplified ([`in_simplified`]): the
//! examples and the typical rating are Simplified, and the model rated
//! Traditional text lower as it was than converted.
//!
//! **Fitting the computer.** llama.cpp puts as many layers on the graphics
//! card as its free memory holds, keeping 1 GiB free (`--fit`; all 33 on a
//! 4 GB card or more, part of them on a 3 GB one, the rest on the CPU): the
//! ratings are the same, only the speed differs. Its prompt cache is off and
//! its checkpoints few ([`BASE_ARGS`]), so the server stays near 4.1 GB of
//! memory instead of growing to 9 GB and more. It starts only with
//! [`memory_needed`] free and is stopped when the computer runs low while
//! rating; a start after hanstat ended with the model loaded (a crash)
//! pauses instead of loading it again ([`Phase::Paused`]).
//!
//! What the rater did (downloads, starting llama.cpp, each book's samples
//! and answers, and the reason for every failure) goes to `style.log` next
//! to it, written anew each time a [`Rater`] starts ([`Log`]).

use crate::extract::{Book, SectionKind};
use crate::llm::{self, PoolCall, Running, Task};
pub use crate::llm::{
    FreeMemory, Mode, Server, free_memory, list_devices, memory_needed, supported,
};
use crate::models::{self, LLAMA_CPP, STYLE_LLM};
use crate::script::{self, Variant};
use hanstat_reading_core::lang::Lang;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Bumped whenever the samples, prompt or model change, so that older
/// ratings are made again. 2: Traditional samples converted to Simplified.
pub const VERSION: u32 = 2;
/// Where the samples are taken, as shares of the body text.
pub const POSITIONS: [f64; 4] = [0.30, 0.45, 0.60, 0.75];
/// Chinese characters in each sample (from whole paragraphs, so a little more).
pub const SAMPLE_HAN: usize = 3000;
/// A book with fewer Chinese characters in its body is not rated.
pub const MIN_HAN: usize = 2000;
/// The rating that counts as typical: the median of the 20 novels measured.
/// The reading path asks more of a book above it and less below.
pub const TYPICAL: f32 = 5.95;

/// What a rating was made with; one made otherwise is out of date.
pub fn method() -> &'static str {
    static METHOD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    METHOD.get_or_init(|| format!("{}/v{VERSION}", STYLE_LLM.id))
}

pub fn method_for(lang: Lang) -> &'static str {
    static KOREAN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    static JAPANESE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    static ENGLISH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    static GERMAN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    static FRENCH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    static SPANISH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    static INDONESIAN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    match lang {
        Lang::Ko => KOREAN.get_or_init(|| format!("{}/ko/v1", STYLE_LLM.id)),
        Lang::Ja => JAPANESE.get_or_init(|| format!("{}/ja/v1", STYLE_LLM.id)),
        Lang::En => ENGLISH.get_or_init(|| format!("{}/en/v1", STYLE_LLM.id)),
        Lang::De => GERMAN.get_or_init(|| format!("{}/de/v1", STYLE_LLM.id)),
        Lang::Fr => FRENCH.get_or_init(|| format!("{}/fr/v1", STYLE_LLM.id)),
        Lang::Es => SPANISH.get_or_init(|| format!("{}/es/v1", STYLE_LLM.id)),
        Lang::Id => INDONESIAN.get_or_init(|| format!("{}/id/v1", STYLE_LLM.id)),
        Lang::Zh => method(),
    }
}

fn is_han(c: char) -> bool {
    matches!(c, '\u{4e00}'..='\u{9fff}' | '\u{3400}'..='\u{4dbf}')
}

fn han(s: &str) -> usize {
    s.chars().filter(|&c| is_han(c)).count()
}

/// A sample ends with the paragraph that reaches [`SAMPLE_HAN`], unless that
/// paragraph goes this many Chinese characters beyond it: then it is cut.
const OVERSHOOT: usize = 1000;

/// The start of `s` up to its `n`th Chinese character.
fn script_prefix(s: &str, n: usize, letter: fn(char) -> bool) -> &str {
    let mut seen = 0;
    for (i, c) in s.char_indices() {
        if letter(c) {
            if seen == n {
                return &s[..i];
            }
            seen += 1;
        }
    }
    s
}

/// The samples rated for a book: whole paragraphs from about [`SAMPLE_HAN`]
/// Chinese characters before to after each of [`POSITIONS`] of its body
/// text (the sections in reading order, after any short ones at the start:
/// cover, contents, blurb). `None` if the body is shorter than [`MIN_HAN`].
pub fn samples(book: &Book) -> Option<Vec<String>> {
    let letter: fn(char) -> bool = match book.lang {
        Lang::Ko => crate::korean::is_syllable,
        Lang::Ja => crate::japanese::is_counted_char,
        Lang::Zh => is_han,
        l if l.is_latin() => char::is_alphabetic,
        _ => is_han,
    };
    let count = |s: &str| s.chars().filter(|&c| letter(c)).count();
    let body: Vec<&Vec<String>> = book
        .sections
        .iter()
        .filter(|s| s.kind == SectionKind::Body)
        .map(|s| &s.paragraphs)
        .collect();
    let start = body
        .iter()
        .position(|ps| ps.iter().map(|p| count(p)).sum::<usize>() >= 1000)
        .unwrap_or(0);
    let paras: Vec<&str> = body[start..]
        .iter()
        .flat_map(|ps| ps.iter().map(|p| p.trim()))
        .filter(|p| !p.is_empty())
        .collect();
    let counts: Vec<usize> = paras.iter().map(|p| count(p)).collect();
    let total: usize = counts.iter().sum();
    if total < MIN_HAN {
        return None;
    }
    let mut cum = Vec::with_capacity(counts.len());
    let mut acc = 0;
    for &c in &counts {
        cum.push(acc);
        acc += c;
    }
    Some(
        POSITIONS
            .iter()
            .map(|&pos| {
                let target = (total as f64 * pos - SAMPLE_HAN as f64 / 2.0).max(0.0) as usize;
                let mut i = cum.iter().position(|&c| c >= target).unwrap_or(0);
                let (mut out, mut n) = (Vec::new(), 0);
                while i < paras.len() && n < SAMPLE_HAN {
                    let left = SAMPLE_HAN - n;
                    if counts[i] > left + OVERSHOOT {
                        // A whole chapter as one paragraph: cut it, so that
                        // the sample fits the model's context.
                        out.push(script_prefix(paras[i], left, letter));
                        break;
                    }
                    out.push(paras[i]);
                    n += counts[i];
                    i += 1;
                }
                out.join("\n")
            })
            .collect(),
    )
}

/// `samples` as the model rates them: in Simplified, converted character by
/// character ([`script::fold_t2s`]) if they are Traditional, and whether
/// they were. Mixed text is left as it is: converting would also change
/// Simplified words that use a "Traditional" character (著名 → 着名).
///
/// The prompt's examples and [`TYPICAL`] are Simplified, and the model
/// rated Traditional text lower as it was than converted: by 0.19 on 16
/// Taiwanese editions (95% interval 0.17 to 0.21; 61 of 64 samples rose),
/// while 10 Simplified novels converted to Traditional did not move
/// (+0.03, −0.02 to +0.09). Measured 2026-11-17 with `examples/style_script_eval.rs`.
pub fn in_simplified(samples: Vec<String>) -> (Vec<String>, bool) {
    let t = &*script::TABLES;
    let (mut trad, mut simp) = (0u64, 0u64);
    for c in samples.iter().flat_map(|s| s.chars()) {
        trad += t.trad_only.contains(&c) as u64;
        simp += t.simp_only.contains(&c) as u64;
    }
    if script::classify(trad, simp) == Variant::Traditional {
        (samples.iter().map(|s| script::fold_t2s(s)).collect(), true)
    } else {
        (samples, false)
    }
}

/// One book's rating.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rating {
    /// Mean of `samples`, 1 (plain, spoken) to 9 (near classical Chinese).
    pub score: f32,
    /// Each sample's rating, in [`POSITIONS`] order.
    pub samples: Vec<f32>,
    /// [`method`] when it was made.
    pub method: String,
    /// Seconds since the Unix epoch.
    pub rated: u64,
}

impl Rating {
    /// A word for where the rating falls among the 20 novels measured (5.4
    /// to 6.6): 5 of them plain, 7 typical, 4 literary, 4 very literary.
    pub fn label(&self) -> &'static str {
        if self.method == method_for(Lang::Ko) {
            "Korean prose"
        } else if self.method == method_for(Lang::Ja) {
            "Japanese prose"
        } else {
            label(self.score)
        }
    }
}

/// See [`Rating::label`].
pub fn label(score: f32) -> &'static str {
    match score {
        s if s < 5.6 => "Plain",
        s if s < 6.0 => "Typical",
        s if s < 6.3 => "Literary",
        _ => "Very literary",
    }
}

/// The ratings made so far, by History id, in `style.json` next to the History.
#[derive(Default, Serialize, Deserialize)]
pub struct Store {
    books: HashMap<String, Rating>,
}

impl Store {
    pub fn path() -> PathBuf {
        models::app_dir().join("style.json")
    }

    /// Missing file → empty; an unreadable one is reported (and replaced on the next save).
    pub fn load() -> (Store, Option<String>) {
        // An unreadable file is kept aside and reported by the saver.
        (
            crate::saver::load_json(&Self::path()).unwrap_or_default(),
            None,
        )
    }

    pub fn save(&self) -> Result<(), String> {
        crate::saver::write(&Self::path(), serde_json::to_vec_pretty(self).unwrap())
    }

    /// The book's rating, if made with the current [`method`].
    pub fn get(&self, id: &str) -> Option<&Rating> {
        self.books.get(id).filter(|r| {
            r.method == method()
                || r.method == method_for(Lang::Ko)
                || r.method == method_for(Lang::Ja)
        })
    }

    pub fn get_for(&self, id: &str, lang: Lang) -> Option<&Rating> {
        self.books.get(id).filter(|r| r.method == method_for(lang))
    }

    pub fn insert(&mut self, id: String, r: Rating) {
        self.books.insert(id, r);
    }

    /// Ratings of the current method, by id.
    pub fn current_for(&self, lang: Lang) -> HashMap<&str, f32> {
        self.books
            .iter()
            .filter(|(_, r)| r.method == method_for(lang))
            .map(|(id, r)| (id.as_str(), r.score))
            .collect()
    }

    /// Iterate over all stored ratings keyed by book SHA-256 id.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Rating)> {
        self.books.iter().map(|(id, r)| (id.as_str(), r))
    }
}

/// What the rater did, to find out why a book was not rated: `style.log`
/// next to `style.json`, replaced each time a [`Rater`] starts. Each line
/// starts with the seconds since then. A log that cannot be written is
/// left out; rating goes on without it.
#[derive(Clone, Default)]
pub struct Log(Option<Arc<Mutex<(std::fs::File, Instant)>>>);

impl Log {
    pub fn path() -> PathBuf {
        models::app_dir().join("style.log")
    }

    /// Start the log afresh, with what is used and when.
    pub fn create() -> Log {
        let p = Self::path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let log = match std::fs::File::create(&p) {
            Ok(f) => Log(Some(Arc::new(Mutex::new((f, Instant::now()))))),
            Err(_) => Log(None),
        };
        let state = |m: &models::Model| {
            if m.is_cached() {
                "downloaded"
            } else {
                "not downloaded"
            }
        };
        log.line(format!(
            "夜读 {} on {}-{}, {} UTC; rating method {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            utc(crate::history::now()),
            method()
        ));
        log.line(format!(
            "llama.cpp {} in {} ({}); model in {} ({})",
            LLAMA_CPP.id,
            LLAMA_CPP.dir().display(),
            state(&LLAMA_CPP),
            STYLE_LLM.dir().display(),
            state(&STYLE_LLM),
        ));
        log
    }

    /// Add `msg`; its later lines are indented under the first.
    pub fn line(&self, msg: impl AsRef<str>) {
        let Some(f) = &self.0 else { return };
        let mut g = f.lock().unwrap_or_else(|e| e.into_inner());
        let t = g.1.elapsed().as_secs_f64();
        let text = msg.as_ref().trim_end().replace('\n', "\n           ");
        let _ = writeln!(g.0, "[{t:8.1}] {text}");
    }
}

/// `secs` since the Unix epoch as `YYYY-MM-DD hh:mm:ss`.
fn utc(secs: u64) -> String {
    // Howard Hinnant's civil_from_days.
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

const SYSTEM: &str = "你是对外汉语阅读分级专家。你只评估文风难度，并且假设读者认识文中的每一个词语、人名和术语；生词多少完全不计入评分。评分范围1到9，2、4、6、8为相邻等级之间的中间值，请充分使用整个量表。

【示例与等级】（示例只为说明文风，读者认识其中所有词语）
等级1：
“你吃饭了吗？”“还没。你呢？”“我也没有。走，一起去吧。”他笑了笑，拿起包就走。外面下雨了。两个人站在门口，看了看天。“没带伞。”“那就跑吧！”
等级3：
早上七点，林小雨像平时一样走进公司。办公室里还没有什么人，她打开电脑，给自己倒了一杯热水。窗外的天有点阴，好像要下雨。她想起昨天经理说的话，心里有些不安，但还是决定先把手上的工作做完。
等级5：
他站在走廊尽头，看着窗外那片被夕阳染成橘红色的天空，心里那点说不清道不明的烦躁慢慢沉了下去。这些年他习惯了独来独往，习惯了把所有情绪都压在一张若无其事的脸后面，可偏偏是这个人，三言两语就让他乱了阵脚。
等级7：
是夜，长街寂寂，唯有更夫的梆子声自巷口遥遥传来。他倚窗独坐，案上残灯如豆，映得那封未拆的书信忽明忽暗。昔年纵马长安的少年，如今鬓边竟已染了霜色；而那些说好要同饮一壶酒的人，或葬于边关黄沙，或隐于江湖烟雨，再无一人可问归期。
等级9：
时值深秋，朔风渐起，庭前梧桐萧萧而下。公负手立于阶前，良久乃叹曰：“吾少时读书，自谓可致君尧舜，今观之，不过一腐儒耳。”左右皆默然，莫敢对。是岁冬，公卒于任，年五十有三。";

/// Asked of each sample; its rating is the mean of the answers. The overall
/// question alone rates about as consistently, but the mean is what was
/// checked against a reader.
const QUESTIONS: [&str; 5] = [
    "对照上面的示例，这段原文的整体文风难度是几级？",
    "只看句法：句子长度、长定语、从句与插入成分的嵌套程度。1为短小单句，9为大量长句与多层嵌套。这段原文是几级？",
    "只看语体：书面语、文言词汇与文言句式、四字格和成语的密度。1为纯口语，9为接近文言。这段原文是几级？",
    "只看修辞与描写：比喻、排比、意象、景物与心理描写的密度和含蓄程度。1为几乎没有，9为通篇密集且含蓄。这段原文是几级？",
    "只看叙事跟读难度：视角与时间的跳跃、省略和暗示、需要推断言外之意的对话。1为线性直白，9为频繁跳跃且大量留白。这段原文是几级？",
];

/// The request for one question about a sample. The sample comes before the
/// question, so the server reuses its processed prompt for the next question.
const KOREAN_SYSTEM: &str = "당신은 한국어를 제2언어로 읽는 성인을 위한 문체 평가자입니다. 독자가 본문의 모든 어휘 뜻을 안다고 가정하세요. 단어의 희귀함, 주제 전문성, 글자 수 자체를 근거로 삼지 마세요. 요청받은 요소를 1에서 9까지 평가하고 답은 아라비아 숫자 한 자리만 쓰세요.
1 일상에서 바로 이해되는 말투, 짧고 직접적인 구조. 예: “지금 집에 가요. 내일 봐요.”
3 사건이나 설명이 순서대로 이어지는 평이한 글. 예: “아침에 늦게 일어나서 지하철을 놓쳤다. 다음 차를 기다렸다.”
5 보통의 문어체. 절과 수식이 조금 복잡하거나 문맥으로 알아낼 것이 있다. 예: “오래 비어 있던 방을 치우고 나니 생각보다 시간이 많이 흘러 있었다.”
7 여러 겹의 절이나 간접 표현 때문에 독자가 관계를 복원해야 하는 글. 예: “내가 떠난 뒤에도 그곳에 남으리라 믿었던 사람 가운데 내게 작별을 고한 이는 없었다.”
9 복잡한 문체와 생략 또는 비유가 겹쳐 독자가 뜻을 여러 단계로 복원해야 하는 글. 예: “발자국 하나 남기지 못하였거늘, 돌아갈 곳이라 여겼던 그 적막은 누구의 몫이던가.”
발췌문이 짧아도 판단할 수 있는 범위에서만 평가하세요. 2, 4, 6, 8은 중간일 때 사용하세요.";

const KOREAN_QUESTIONS: [&str; 5] = [
    "전체적으로 문체를 이해하기가 얼마나 어려운가요?",
    "절이 겹치는 구조, 수식 관계, 문장 연결을 파악하기가 얼마나 어려운가요?",
    "높임, 말투, 문어적 표현과 문법 형식을 이해하기가 얼마나 어려운가요?",
    "비유나 간접 표현의 뜻을 이해하기가 얼마나 어려운가요?",
    "생략된 주체, 사건의 순서, 직접 드러나지 않은 내용을 추론하기가 얼마나 어려운가요?",
];

const JAPANESE_SYSTEM: &str = "あなたは日本語を第二言語として読む成人のための文体難易度評価者です。読者は本文のすべての語彙・人名・専門用語を知っていると仮定してください。単語の難しさや漢字の読み自体は評価に入れず、文体そのものだけを1から9で評価し、アラビア数字1桁のみで答えてください。2、4、6、8は隣り合う段階の中間として積極的に使ってください。

【基準と例文】（読者は語彙をすべて知っている前提）
1：短い会話や単純な単文中心で、そのまま意味が取れる平易な文体。
例：「もう帰るの？」「うん、明日も早いから。」「そっか、またね。」彼は笑ってかばんを持ち、駅へ向かって歩き出した。
3：出来事や説明が時間順に素直に続く、読みやすい現代の地の文（軽小説や一般的なエッセイなど）。
例：朝七時に起きて、急いで支度をした。駅に着くと、ちょうど電車がホームに入ってくるところだった。昨日の会議で言われたことを思い出し、少し気が重くなったが、まずは目の前の仕事を片づけることにした。
5：標準的な現代小説の書き言葉。修飾節や心理描写がほどよく重なり、文脈からの補完も要する。
例：長いあいだ空き家になっていた部屋を片づけていると、思った以上に時間が経っていたことに気づく。何気ない一言に心を乱される自分を、彼はいつもの無表情の奥に押し込めようとしていた。
7：長い連体修飾や複文、敬語・硬い書き言葉、省略された主語や含蓄ある比喩が重なり、読み解きを要する文学的文体。
例：かつて共に盃を交わした者たちのうち、いまなおこの都に留まり、変わらぬ面持ちで再会を果たせる者が幾人いようか。窓辺にひとり佇み、封を切らぬままの書状を見つめる視線は、遠い歳月の向こうへと沈んでいった。
9：文語調・漢文訓読調・重層的な省略と古典的修辞が通篇にわたり、何段階もの解釈を要する極めて難解な文体。
例：秋風すでに立ち、庭前の梧桐は音もなく散り敷く。翁は階前に佇み、良久しくして嘆じて曰く、「吾、少時より書を読み、世を済わんと志せども、今これを観れば一介の腐儒に過ぎず」と。左右みな黙然として対うる者なし。";

const JAPANESE_QUESTIONS: [&str; 5] = [
    "上の基準に照らして、この原文の全体的な文体難易度は何段階ですか？",
    "統語・文構造のみ：一文の長さ、長い連体修飾、複文や挿入句の入れ子の深さを評価してください。1は短い単文中心、9は長い複文と多層的な修飾です。何段階ですか？",
    "文体・待遇表現のみ：敬語、硬い書き言葉、漢語的・文語的な表現や文法形式の密度を評価してください。1はくだけた口語、9は文語・古典調です。何段階ですか？",
    "修辞と描写のみ：比喩、情景描写、心理描写、会話の少なさや表現の含蓄の深さを評価してください。1は直截で会話中心、9は緻密で含蓄に富む描写です。何段階ですか？",
    "省略と文脈推論のみ：主語・目的語の省略、視点や時間の飛躍、行間や言外の意味を補う難しさを評価してください。1は明示的で直線的、9は省略と飛躍が極めて多い文体です。何段階ですか？",
];

const ENGLISH_SYSTEM: &str = "You are a literary prose difficulty rater for English books (1 = easiest graded/children's prose, 9 = densest archaic/modernist literary prose). Judge syntax, register, idiomatic density, figurative language, and implicit context — not raw vocabulary rarity alone.\n\
1: Very short simple sentences, plain everyday dialogue, concrete action.\n\
3: Clear modern fiction or young-adult prose, straightforward dialogue and narration.\n\
5: Standard adult literary or classic 19th/20th-century prose with varied clauses and idioms.\n\
7: Complex literary or philosophical prose with long periodic sentences, irony, and dense metaphor.\n\
9: Archaic, experimental, or deeply allusive prose requiring sustained close reading.\n\
Output only a single digit 1–9.";

const ENGLISH_QUESTIONS: [&str; 5] = [
    "Using the rubric above, what is the overall stylistic difficulty of this passage?",
    "Syntax only: sentence length, subordination, periodic clauses, and inversion (1 = short simple sentences, 9 = long nested clauses). Rating?",
    "Register and idiom only: formal/literary/archaic register and figurative or idiomatic density (1 = plain colloquial, 9 = archaic or elevated literary). Rating?",
    "Rhetoric and imagery only: metaphor, psychological nuance, irony, and low dialogue share (1 = direct and dialogue-heavy, 9 = dense, layered prose). Rating?",
    "Implicit context only: ellipsis, perspective shifts, cultural allusion, and reading between the lines (1 = explicit and linear, 9 = highly implicit). Rating?",
];

const GERMAN_SYSTEM: &str = "Du bewertest die stilistische Leseschwierigkeit deutscher Buchprosa auf einer Skala von 1 (sehr einfach) bis 9 (äußerst anspruchsvoll). Beurteile Satzbau (Schachtelsätze), Stilregister, Konjunktiv, Komposita-Dichte und impliziten Kontext.\n\
1: Sehr kurze Hauptsätze, einfache Alltagssprache und direkte Dialoge.\n\
3: Klare moderne Unterhaltungs- oder Jugendliteratur mit einfachem Satzbau.\n\
5: Gehobene moderne oder klassische Belletristik mit Nebensätzen und Bildsprache.\n\
7: Komplexe literarische oder philosophische Prosa mit langen Schachtelsätzen, Konjunktiv und dichter Metaphorik.\n\
9: Äußerst verdichtete, archaische oder experimentelle Prosa mit mehrschichtiger Syntax.\n\
Gib nur eine einzelne Ziffer von 1 bis 9 aus.";

const GERMAN_QUESTIONS: [&str; 5] = [
    "Welche stilistische Gesamtschwierigkeit hat dieser Text nach obigem Maßstab?",
    "Nur Satzbau: Satzlänge, Nebensatz-Verschachtelung (Schachtelsätze) und Klammerstrukturen (1 = kurze Hauptsätze, 9 = stark verschachtelt). Stufe?",
    "Nur Register und Grammatik: gehobene Schriftsprache, Konjunktiv I/II, Partizipialkonstruktionen und Komposita-Dichte (1 = schlichte Alltagssprache, 9 = sehr gehoben/archaisch). Stufe?",
    "Nur Rhetorik und Beschreibung: Metaphorik, Ironie, psychologische Tiefe und geringer Dialoganteil (1 = direkt/dialogreich, 9 = hochverdichtet). Stufe?",
    "Nur Kontext und Implizitheit: Auslassungen, Perspektivwechsel und schwer erschließbare Bezüge (1 = explizit und linear, 9 = stark implizit). Stufe?",
];

const FRENCH_SYSTEM: &str = "Vous évaluez la difficulté stylistique d'un texte littéraire français sur une échelle de 1 (très simple) à 9 (extrêmement complexe). Évaluez la syntaxe, les temps littéraires (passé simple, imparfait du subjonctif), le registre, la rhétorique et l'implicite.\n\
1 : Phrases très courtes, langage quotidien simple et dialogues directs.\n\
3 : Fiction moderne claire et accessible, syntaxe fluide.\n\
5 : Roman littéraire ou classique au passé simple, phrases variées et style soigné.\n\
7 : Prose littéraire ou philosophique dense, longues périodes, subjonctif imparfait et métaphores soutenues.\n\
9 : Prose archaïque, expérimentale ou très allusive exigeant une lecture attentive.\n\
Répondez uniquement par un seul chiffre de 1 à 9.";

const FRENCH_QUESTIONS: [&str; 5] = [
    "Selon cette échelle, quelle est la difficulté stylistique globale de cet extrait ?",
    "Syntaxe uniquement : longueur des phrases, propositions subordonnées et enchâssements (1 = phrases courtes simples, 9 = longues périodes complexes). Note ?",
    "Registre et temps littéraires uniquement : langue soutenue, passé simple, imparfait du subjonctif, tournures littéraires (1 = familier/courant, 9 = très soutenu/archaïque). Note ?",
    "Rhétorique et description uniquement : métaphores, nuances psychologiques, ironie et faible part de dialogue (1 = direct et dialogué, 9 = très dense). Note ?",
    "Implicite uniquement : ellipses, changements de point de vue, allusions et sous-entendus (1 = explicite et linéaire, 9 = fortement implicite). Note ?",
];

const SPANISH_SYSTEM: &str = "Evalúas la dificultad estilística de un texto literario en español en una escala del 1 (muy sencillo) al 9 (extremadamente complejo). Juzga la sintaxis, el registro y los tiempos literarios (subjuntivo imperfecto/futuro, hipérbaton, arcaísmos), la retórica y lo implícito, suponiendo que el lector conoce todas las palabras.\n\
1: Frases muy breves, lenguaje cotidiano sencillo y diálogo directo.\n\
3: Ficción moderna clara y fluida, sintaxis accesible.\n\
5: Novela literaria contemporánea o clásica con oraciones subordinadas variadas y estilo cuidado.\n\
7: Prosa literaria o filosófica densa, períodos largos, subjuntivo literario, metáforas elaboradas o regionalismos marcados.\n\
9: Prosa barroca, del Siglo de Oro, experimental o altamente alusiva que exige lectura muy atenta.\n\
Responde únicamente con un solo dígito del 1 al 9.";

const SPANISH_QUESTIONS: [&str; 5] = [
    "Según esta escala, ¿cuál es la dificultad estilística general de este fragmento?",
    "Solo sintaxis: longitud de las oraciones, subordinación, incisos e hipérbaton (1 = frases cortas simples, 9 = períodos largos complejos). ¿Nota?",
    "Solo registro y gramática literaria: prosa culta, subjuntivo literario, enclíticos y giros clásicos o arcaicos (1 = coloquial/sencillo, 9 = muy culto/arcaico). ¿Nota?",
    "Solo retórica y descripción: metáforas, ironía, densidad psicológica y poca proporción de diálogo (1 = directo y dialogado, 9 = muy denso). ¿Nota?",
    "Solo lo implícito: elipsis, cambios de perspectiva, alusiones y sobreentendidos (1 = explícito y lineal, 9 = muy implícito). ¿Nota?",
];

const INDONESIAN_SYSTEM: &str = "Anda menilai tingkat kesulitan gaya bahasa sebuah teks sastra berbahasa Indonesia pada skala 1 (sangat sederhana) hingga 9 (sangat rumit). Nilai struktur kalimat, ragam bahasa (baku, percakapan sehari-hari, bahasa gaul, atau ejaan lama/sastra klasik), retorika, dan makna tersirat, dengan anggapan pembaca sudah mengetahui kosakatanya.\n\
1: Kalimat sangat pendek, bahasa sederhana seperti buku cerita anak, dan alur langsung.\n\
3: Fiksi modern yang jelas dan mengalir, struktur kalimat mudah diikuti.\n\
5: Novel sastra modern atau populer dengan kalimat majemuk beragam, perpaduan ragam baku dan percakapan, serta gaya penceritaan yang terolah.\n\
7: Prosa sastra atau esai padat, kalimat panjang bertingkat, metafora berlapis, bahasa percakapan kental/dialek daerah, atau bahasa klasik/ejaan lama.\n\
9: Prosa puitis, filosofis, eksperimental, atau klasik yang sangat padat dan penuh makna tersirat.\n\
Jawab hanya dengan satu angka dari 1 sampai 9.";

const INDONESIAN_QUESTIONS: [&str; 5] = [
    "Menurut skala di atas, berapa tingkat kesulitan gaya bahasa keseluruhan kutipan ini?",
    "Khusus struktur kalimat: panjang kalimat, anak kalimat bertingkat, inversi, dan kerumitan sintaksis (1 = kalimat tunggal pendek, 9 = kalimat majemuk bertingkat yang panjang dan rumit). Angka?",
    "Khusus ragam bahasa dan ejaan: bahasa baku formal, percakapan sehari-hari/gaul, pengaruh daerah, atau gaya klasik/ejaan lama (1 = bahasa sehari-hari lugas dan baku sederhana, 9 = sangat klasik, sangat kolokial/dialek, atau ejaan lama yang padat). Angka?",
    "Khusus retorika dan deskripsi: metafora, ironi, kedalaman psikologis, dan perbandingan narasi dengan dialog (1 = langsung dan banyak dialog, 9 = sangat padat dan kiasan). Angka?",
    "Khusus konteks dan makna tersirat: elipsis, perpindahan sudut pandang, sindiran, dan acuan yang tidak dijelaskan (1 = gamblang dan runtut, 9 = sangat tersirat). Angka?",
];

fn request(sample: &str, question: &str, lang: Lang) -> serde_json::Value {
    let (system, prompt) = match lang {
        Lang::Ko => (
            KOREAN_SYSTEM,
            format!("본문：\n{sample}\n\n{question} 숫자 한 자리만 출력하세요."),
        ),
        Lang::Ja => (
            JAPANESE_SYSTEM,
            format!("原文：\n{sample}\n\n{question}アラビア数字1桁のみを出力してください。"),
        ),
        Lang::En => (
            ENGLISH_SYSTEM,
            format!("Passage:\n{sample}\n\n{question} Output a single digit 1–9 only."),
        ),
        Lang::De => (
            GERMAN_SYSTEM,
            format!("Textauszug:\n{sample}\n\n{question} Gib nur eine einzelne Ziffer (1–9) aus."),
        ),
        Lang::Fr => (
            FRENCH_SYSTEM,
            format!("Extrait :\n{sample}\n\n{question} Répondez par un seul chiffre (1–9)."),
        ),
        Lang::Es => (
            SPANISH_SYSTEM,
            format!("Fragmento:\n{sample}\n\n{question} Responde solo con un dígito (1–9)."),
        ),
        Lang::Id => (
            INDONESIAN_SYSTEM,
            format!("Kutipan:\n{sample}\n\n{question} Jawab hanya dengan satu angka (1–9)."),
        ),
        Lang::Zh => (
            SYSTEM,
            format!("原文：\n{sample}\n\n{question}只输出一个数字。"),
        ),
    };
    serde_json::json!({
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": prompt},
        ],
        "max_tokens": 1,
        "temperature": 0,
        "logprobs": true,
        "top_logprobs": 20,
        "chat_template_kwargs": {"enable_thinking": false},
        "cache_prompt": true,
    })
}

/// The expected digit 1–9 from the answer's top probabilities, if the
/// digits have at least half of the probability.
fn expected_digit(resp: &serde_json::Value) -> Result<f32, String> {
    let top = resp["choices"][0]["logprobs"]["content"][0]["top_logprobs"]
        .as_array()
        .ok_or("the answer has no probabilities")?;
    let (mut mass, mut sum) = (0f64, 0f64);
    for t in top {
        let (Some(tok), Some(lp)) = (t["token"].as_str(), t["logprob"].as_f64()) else {
            continue;
        };
        if let Ok(d @ 1..=9) = tok.trim().parse::<u32>() {
            let p = lp.exp();
            mass += p;
            sum += p * d as f64;
        }
    }
    if mass < 0.5 {
        let tops: Vec<String> = top
            .iter()
            .take(5)
            .map(|t| {
                format!(
                    "{:?} {:.0}%",
                    t["token"].as_str().unwrap_or("?"),
                    t["logprob"].as_f64().unwrap_or(f64::NEG_INFINITY).exp() * 100.0
                )
            })
            .collect();
        return Err(format!(
            "the model did not answer with a digit ({:?}; most likely: {})",
            resp["choices"][0]["message"]["content"],
            tops.join(", ")
        ));
    }
    Ok((sum / mass) as f32)
}

impl Server {
    /// One sample's rating, 1 to 9: the mean answer to [`QUESTIONS`].
    pub fn rate(&self, sample: &str) -> Result<f32, String> {
        self.rate_for(sample, Lang::Zh)
    }

    fn rate_for(&self, mut sample: &str, lang: Lang) -> Result<f32, String> {
        if !lang.is_zh() {
            // Reserve room for the rubric, chat template, and question.
            loop {
                let count = self.token_count(sample)?;
                if count <= 6_000 {
                    break;
                }
                let mut end = sample.len() * 6_000 / count;
                while !sample.is_char_boundary(end) {
                    end -= 1;
                }
                sample = &sample[..end];
            }
        }
        let questions = match lang {
            Lang::Ko => &KOREAN_QUESTIONS,
            Lang::Ja => &JAPANESE_QUESTIONS,
            Lang::En => &ENGLISH_QUESTIONS,
            Lang::De => &GERMAN_QUESTIONS,
            Lang::Fr => &FRENCH_QUESTIONS,
            Lang::Es => &SPANISH_QUESTIONS,
            Lang::Id => &INDONESIAN_QUESTIONS,
            Lang::Zh => &QUESTIONS,
        };
        let mut answers = Vec::with_capacity(questions.len());
        for (k, q) in questions.iter().enumerate() {
            let v = self
                .chat_json(&request(sample, q, lang))
                .map_err(|e| format!("Question {}: {e}", k + 1))?;
            answers.push(expected_digit(&v).map_err(|e| format!("Question {}: {e}", k + 1))?);
        }
        let mean = answers.iter().sum::<f32>() / answers.len() as f32;
        self.log.line(format!(
            "    answers {} → {mean:.2}",
            answers
                .iter()
                .map(|a| format!("{a:.2}"))
                .collect::<Vec<_>>()
                .join(" ")
        ));
        Ok(mean)
    }

    /// A book's rating; `Ok(None)` if it is too short to rate.
    pub fn rate_book(&self, book: &Book) -> Result<Option<Rating>, String> {
        let Some(samples) = prepare_samples(book, &self.log) else {
            return Ok(None);
        };
        let mut scores = Vec::with_capacity(samples.len());
        for (k, s) in samples.iter().enumerate() {
            log_sample(&self.log, k, samples.len(), s);
            scores.push(self.rate_for(s, book.lang)?);
        }
        Ok(Some(Rating {
            score: scores.iter().sum::<f32>() / scores.len() as f32,
            samples: scores,
            method: method_for(book.lang).to_owned(),
            rated: crate::history::now(),
        }))
    }
}

fn prepare_samples(book: &Book, log: &Log) -> Option<Vec<String>> {
    if !book.lang.is_zh() {
        return samples(book);
    }
    let body: Vec<_> = book
        .sections
        .iter()
        .filter(|s| s.kind == SectionKind::Body)
        .collect();
    log.line(format!(
        "  {}: {} sections, {} of them body text with {} paragraphs and {} Chinese characters",
        book.format,
        book.sections.len(),
        body.len(),
        body.iter().map(|s| s.paragraphs.len()).sum::<usize>(),
        body.iter()
            .flat_map(|s| &s.paragraphs)
            .map(|p| han(p))
            .sum::<usize>()
    ));
    let samples = samples(book)?;
    let (samples, converted) = in_simplified(samples);
    if converted {
        log.line("  Traditional: rated converted to Simplified, character by character");
    }
    Some(samples)
}

fn log_sample(log: &Log, k: usize, total: usize, s: &str) {
    log.line(format!(
        "  sample {} of {} at {:.0}%: {} Chinese characters, {} in all, starting {:?}",
        k + 1,
        total,
        POSITIONS[k] * 100.0,
        han(s),
        s.chars().count(),
        s.chars().take(20).collect::<String>()
    ));
}

/// A book to rate.
#[derive(Clone, Debug)]
pub struct Job {
    /// History id.
    pub id: String,
    pub path: PathBuf,
    pub title: String,
    pub lang: Lang,
}

/// What became of a job.
pub enum Outcome {
    Rated(String, Rating),
    /// Too short, unreadable or gone: (id, why).
    Skipped(String, String),
}

/// What the rater is doing, for the status bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    /// Downloading llama.cpp and the model (bytes).
    Downloading { done: u64, total: u64 },
    /// Not enough free memory to start the server ([`memory_needed`]):
    /// why, looked at again every few seconds.
    WaitingForMemory(String),
    /// Loading the model.
    Starting,
    /// Rating `title`; `left` books are waiting after it.
    Rating { title: String, left: usize },
    /// The server could not be started, or crashed with every [`Mode`];
    /// nothing is rated until the rater is started again.
    Failed(String),
    /// hanstat ended with the model loaded last time ([`Running`]): why.
    /// Nothing is rated until the rater is started again.
    Paused(String),
}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    stop: bool,
    phase: Phase,
    out: Vec<Outcome>,
    /// How llama.cpp is run ([`Mode::load`] at the start).
    mode: Mode,
    /// Where the running server put the model ([`Server::placement`]).
    placement: Option<String>,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

pub fn download_size() -> u64 {
    Task::Style.download_size()
}

/// Rates books one after another on a background thread using the shared
/// `llama-server` pool ([`crate::llm`]): downloads what is missing, shares
/// the server with reader translation (yielding between samples), and stops
/// the server after a minute idle. Dropping it stops rating.
pub struct Rater {
    shared: Shared,
    stop: Arc<AtomicBool>,
    owns_server: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    log: Log,
}

/// How often a rater waiting for memory looks again.
const MEMORY_RECHECK: Duration = Duration::from_secs(10);

impl Rater {
    /// `notify` is called whenever there is something new to show. Starts
    /// a new [`Log`].
    pub fn new(notify: impl Fn() + Send + 'static) -> Rater {
        let shared: Shared = Arc::default();
        shared.0.lock().unwrap().mode = Mode::load();
        let stop = Arc::new(AtomicBool::new(false));
        let owns_server = Arc::new(AtomicBool::new(false));
        let s = shared.clone();
        let st_flag = stop.clone();
        let owns = owns_server.clone();
        let log = Log::create();
        if Running::left_over(&Running::path()) {
            let why = "Paused: 夜读 closed while the writing-style model was loaded \
                       (a crash, or 夜读 was ended). So that it can't crash again on every start, \
                       rating waits for \"Rate the books without a rating\" in Settings.";
            log.line(why);
            shared.0.lock().unwrap().phase = Phase::Paused(why.into());
        }
        let l = log.clone();
        let thread = std::thread::Builder::new()
            .name("style-rater".into())
            .spawn(move || run(s, st_flag, owns, notify, l))
            .expect("cannot start a thread");
        Rater {
            shared,
            stop,
            owns_server,
            thread: Some(thread),
            log,
        }
    }

    /// Queue `job`; `first`: before the others (the open book).
    pub fn push(&self, job: Job, first: bool) {
        let (m, cv) = &*self.shared;
        let mut st = m.lock().unwrap();
        if let Some(i) = st.queue.iter().position(|j| j.id == job.id) {
            if !first {
                return;
            }
            st.queue.remove(i);
        }
        self.log.line(format!(
            "Queued {}{} ({})",
            job.title,
            if first { ", first: it is open" } else { "" },
            job.path.display()
        ));
        if first {
            st.queue.push_front(job);
        } else {
            st.queue.push_back(job);
        }
        cv.notify_all();
    }

    pub fn phase(&self) -> Phase {
        self.shared.0.lock().unwrap().phase.clone()
    }

    /// How llama.cpp is run now.
    pub fn mode(&self) -> Mode {
        self.shared.0.lock().unwrap().mode
    }

    /// Where the model's layers are while the server runs, or ran last.
    pub fn placement(&self) -> Option<String> {
        self.shared.0.lock().unwrap().placement.clone()
    }

    /// Books waiting, including the one being rated.
    pub fn pending(&self) -> usize {
        let st = self.shared.0.lock().unwrap();
        st.queue.len() + matches!(st.phase, Phase::Rating { .. }) as usize
    }

    /// What was done since the last call.
    pub fn take(&self) -> Vec<Outcome> {
        std::mem::take(&mut self.shared.0.lock().unwrap().out)
    }
}

impl Drop for Rater {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        {
            let mut st = self.shared.0.lock().unwrap();
            st.stop = true;
        }
        // Only kill an active llama-server if the rater itself is the one using it
        // (so turning off style ratings won't kill an in-flight reader translation).
        if self.owns_server.load(Ordering::Acquire) {
            llm::kill_active_child(Some(Task::Style));
        }
        self.shared.1.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        llm::unload_if_idle(Task::Style);
        self.log
            .line("Stopped: the app closed, the setting was turned off or rating started again");
    }
}

fn run(
    shared: Shared,
    stop: Arc<AtomicBool>,
    owns_server: Arc<AtomicBool>,
    notify: impl Fn(),
    log: Log,
) {
    let (m, cv) = &*shared;
    let set = |p: Phase| {
        m.lock().unwrap().phase = p;
        notify();
    };
    let fail = |e: String| {
        log.line(format!(
            "Rating stopped: {e}\nNothing more is rated until it is started again in Settings."
        ));
        set(Phase::Failed(e));
    };

    loop {
        let job = {
            let mut st = m.lock().unwrap();
            loop {
                if st.stop {
                    return;
                }
                if matches!(st.phase, Phase::Failed(_) | Phase::Paused(_)) {
                    st = cv.wait(st).unwrap();
                    continue;
                }
                if let Some(j) = st.queue.pop_front() {
                    break j;
                }
                st = cv.wait(st).unwrap();
            }
        };

        // Ensure llama.cpp and Qwen3.5-4B are downloaded.
        let total = download_size();
        if total > 0 {
            set(Phase::Downloading { done: 0, total });
            let mut base = 0;
            for model in [&LLAMA_CPP, &STYLE_LLM] {
                if model.is_cached() {
                    continue;
                }
                log.line(format!(
                    "Downloading {} ({:.0} MB) to {}",
                    model.id,
                    model.total_size() as f64 / 1e6,
                    model.dir().display()
                ));
                let t = Instant::now();
                let res = model.ensure(&|d, _| {
                    let mut st = m.lock().unwrap();
                    st.phase = Phase::Downloading {
                        done: base + d,
                        total,
                    };
                    drop(st);
                    notify();
                });
                if let Err(e) = res {
                    m.lock().unwrap().queue.push_front(job.clone());
                    fail(format!("Cannot download {}: {e}", model.id));
                    break;
                }
                log.line(format!("Downloaded in {:.0} s", t.elapsed().as_secs_f64()));
                base += model.total_size();
            }
            if matches!(m.lock().unwrap().phase, Phase::Failed(_)) {
                continue;
            }
        }

        let left = m.lock().unwrap().queue.len();
        set(Phase::Rating {
            title: job.title.clone(),
            left,
        });
        log.line(format!("Rating {} ({})", job.title, job.path.display()));
        let t = Instant::now();

        // Extract samples off-lock so we don't block interactive reader translations.
        let extracted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::settings::Settings::load()
                .inputs_for(&job.path, Some(&job.id))
                .load(&job.path, None)
                .map_err(|e| format!("Cannot read the book: {e}"))
                .map(|mut book| {
                    book.lang = job.lang;
                    prepare_samples(&book, &log)
                })
        }))
        .unwrap_or_else(|p| {
            let msg = p
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            Err(format!("Internal error (panic): {msg}"))
        });

        let samples = match extracted {
            Ok(Some(s)) => s,
            Ok(None) => {
                let unit = if job.lang.is_ko() {
                    "Hangul syllables"
                } else {
                    "Chinese characters"
                };
                let why = format!("Fewer than {MIN_HAN} {unit} in the body text");
                log.line(format!("  not rated: {why}"));
                let mut st = m.lock().unwrap();
                st.out.push(Outcome::Skipped(job.id, why));
                st.phase = Phase::Idle;
                drop(st);
                notify();
                continue;
            }
            Err(e) => {
                log.line(format!("  FAILED: {e}"));
                let mut st = m.lock().unwrap();
                st.out.push(Outcome::Skipped(job.id, e));
                st.phase = Phase::Idle;
                drop(st);
                notify();
                continue;
            }
        };

        // Rate one sample at a time through the shared server pool so reader
        // translations can load their model between samples.
        let mut scores = Vec::with_capacity(samples.len());
        let mut book_err: Option<String> = None;
        let mut server_failed: Option<String> = None;
        let mut sample_idx = 0usize;
        let mut said_mem = String::new();

        while sample_idx < samples.len() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let sample = &samples[sample_idx];
            log_sample(&log, sample_idx, samples.len(), sample);

            owns_server.store(true, Ordering::Release);
            let call = llm::with_shared_server(
                Task::Style,
                &stop,
                &log,
                || set(Phase::Starting),
                |info| {
                    let mut st = m.lock().unwrap();
                    st.mode = info.mode;
                    st.placement = info.placement.clone();
                    let left = st.queue.len();
                    st.phase = Phase::Rating {
                        title: job.title.clone(),
                        left,
                    };
                    drop(st);
                    notify();
                },
                |srv| srv.rate_for(sample, job.lang),
            );
            owns_server.store(false, Ordering::Release);

            match call {
                PoolCall::Ok(score, info) => {
                    said_mem.clear();
                    let mut st = m.lock().unwrap();
                    st.mode = info.mode;
                    st.placement = info.placement;
                    scores.push(score);
                    sample_idx += 1;
                }
                PoolCall::InsufficientMemory(why) => {
                    if why != said_mem {
                        log.line(format!("Waiting for memory: {why}"));
                        said_mem = why.clone();
                    }
                    set(Phase::WaitingForMemory(why));
                    let st = m.lock().unwrap();
                    let (st, _) = cv.wait_timeout(st, MEMORY_RECHECK).unwrap();
                    if st.stop {
                        return;
                    }
                }
                PoolCall::AppErr(e) => {
                    book_err = Some(e);
                    break;
                }
                PoolCall::ServerFailed(e) => {
                    server_failed = Some(e);
                    break;
                }
                PoolCall::Cancelled => return,
            }
        }

        if stop.load(Ordering::Relaxed) {
            return;
        }
        if let Some(e) = server_failed {
            m.lock().unwrap().queue.push_front(job);
            fail(e);
            continue;
        }

        let secs = t.elapsed().as_secs_f64();
        let mut st = m.lock().unwrap();
        if st.stop {
            return;
        }
        match book_err {
            None => {
                let r = Rating {
                    score: scores.iter().sum::<f32>() / scores.len() as f32,
                    samples: scores,
                    method: method_for(job.lang).to_owned(),
                    rated: crate::history::now(),
                };
                log.line(format!(
                    "  rated {:.2} ({}) in {secs:.1} s",
                    r.score,
                    r.samples
                        .iter()
                        .map(|x| format!("{x:.2}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                st.out.push(Outcome::Rated(job.id, r));
            }
            Some(e) => {
                log.line(format!("  FAILED after {secs:.1} s: {e}"));
                st.out.push(Outcome::Skipped(job.id, e));
            }
        }
        st.phase = Phase::Idle;
        drop(st);
        notify();
    }
}

/// Percentage points of running words known that one point of rating counts
/// for, by default. Not measured: a judgment that a book rated a point above
/// typical (plain → literary) reads about like one with 2% fewer words known.
pub const DEFAULT_WEIGHT: f32 = 2.0;

/// How much harder a book's writing makes it, in percentage points of running
/// words known: `weight` for each point its rating is above [`TYPICAL`]
/// (negative below). Its difficulty counts it as that much less known, and
/// the reading path raises its target by as much.
pub fn target_offset(score: f32, weight: f32) -> f64 {
    ((score - TYPICAL) * weight) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::Section;

    fn book(paras: Vec<String>) -> Book {
        Book {
            title: None,
            format: "TXT",
            lang: Lang::Zh,
            locale: None,

            sections: vec![
                Section {
                    label: "cover".into(),
                    href: None,
                    kind: SectionKind::Body,
                    paragraphs: vec!["封面".into()],
                },
                Section {
                    label: "1".into(),
                    href: None,
                    kind: SectionKind::Body,
                    paragraphs: paras,
                },
            ],
            notes: vec![],
            cover: None,
        }
    }

    #[test]
    fn samples_at_positions() {
        // 100 paragraphs of 100 characters, each a different character.
        let paras: Vec<String> = (0..100)
            .map(|i| char::from_u32(0x4e00 + i).unwrap().to_string().repeat(100))
            .collect();
        let s = samples(&book(paras)).unwrap();
        assert_eq!(s.len(), 4);
        for (sample, pos) in s.iter().zip(POSITIONS) {
            assert_eq!(han(sample), SAMPLE_HAN);
            // Starts SAMPLE_HAN / 2 before the position (cover skipped).
            let first = sample.chars().next().unwrap() as u32 - 0x4e00;
            assert_eq!(first, ((10_000.0 * pos - 1500.0) / 100.0).ceil() as u32);
        }
    }

    #[test]
    fn huge_paragraphs_are_cut() {
        // Chapters as single paragraphs of 20,000 characters.
        let paras: Vec<String> = (0..5).map(|_| "长".repeat(20_000)).collect();
        for s in samples(&book(paras)).unwrap() {
            assert_eq!(han(&s), SAMPLE_HAN);
        }
        assert_eq!(script_prefix("一a二b三", 2, is_han), "一a二b");
        assert_eq!(script_prefix("一二", 5, is_han), "一二");
    }

    #[test]
    fn short_books_are_not_rated() {
        assert!(samples(&book(vec!["短".repeat(1500)])).is_none());
    }

    #[test]
    fn traditional_is_rated_in_simplified() {
        let trad = vec!["他們說這個問題還沒有解決，於是轉身離開了。".repeat(3)];
        let (out, converted) = in_simplified(trad);
        assert!(converted);
        assert!(out[0].starts_with("他们说这个问题还没有解决，于是转身离开了。"));
        // Simplified, with 著 used as Simplified uses it: left alone.
        let simp = vec!["这位著名作家说，他们还没有解决这个问题。".repeat(3)];
        assert_eq!(in_simplified(simp.clone()), (simp, false));
    }

    #[test]
    fn log_helpers() {
        assert_eq!(utc(0), "1970-01-01 00:00:00");
        assert_eq!(utc(951_868_800), "2000-03-01 00:00:00");
        assert_eq!(utc(1_700_000_000), "2023-11-14 22:13:20");
        assert_eq!(crate::llm::tail_chars("一二三四", 2), "三四");
        assert_eq!(crate::llm::tail_chars("ab", 5), "ab");
    }

    #[test]
    fn digit_expectation() {
        let v = serde_json::json!({"choices": [{"logprobs": {"content": [{"top_logprobs": [
            {"token": "5", "logprob": (0.6f64).ln()},
            {"token": "6", "logprob": (0.3f64).ln()},
            {"token": "x", "logprob": (0.1f64).ln()},
        ]}]}}]});
        let e = expected_digit(&v).unwrap();
        assert!((e - (5.0 * 0.6 + 6.0 * 0.3) / 0.9).abs() < 1e-5);
        let none = serde_json::json!({"choices": [{"logprobs": {"content": [{"top_logprobs": [
            {"token": "A", "logprob": 0.0}]}]}, "message": {"content": "A"}}]});
        assert!(expected_digit(&none).is_err());
    }

    #[test]
    fn japanese_style_samples_method_and_prompt() {
        assert!(method_for(Lang::Ja).ends_with("/ja/v1"));
        assert_ne!(method_for(Lang::Ja), method_for(Lang::Zh));
        assert_ne!(method_for(Lang::Ja), method_for(Lang::Ko));

        // Japanese books count kana + kanji and never fold kanji to Simplified Chinese.
        let mut b = book(vec!["彼女は図書館で古い書物を読んでいた。".repeat(250)]);
        b.lang = Lang::Ja;
        let ss = prepare_samples(&b, &Log::default()).unwrap();
        assert_eq!(ss.len(), 4);
        assert!(ss[0].contains("図書館"));
        assert!(ss[0].contains("読んでいた"));

        let req = request("彼女は静かに微笑んだ。", JAPANESE_QUESTIONS[0], Lang::Ja);
        assert!(
            req["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("文体難易度評価者")
        );
        assert!(
            req["messages"][1]["content"]
                .as_str()
                .unwrap()
                .contains("アラビア数字1桁のみ")
        );

        let mut store = Store::default();
        store.insert(
            "ja-1".into(),
            Rating {
                score: 5.4,
                samples: vec![5.4],
                method: method_for(Lang::Ja).to_owned(),
                rated: 1,
            },
        );
        assert_eq!(store.get("ja-1").unwrap().label(), "Japanese prose");
        assert!(store.get_for("ja-1", Lang::Ja).is_some());
        assert!(store.get_for("ja-1", Lang::Zh).is_none());
    }
}
