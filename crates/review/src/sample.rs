//! A made-up collection for tests and for measuring (`docs/review-plan.md`
//! §13): the same numbers give the same cards. Never the user's data.

use crate::day::Today;
use crate::rules::Rules;
use crate::store::{Card, How, Kind, Memory, Note, Review, Role, Store, Template, anki_id, now_ms};
use crate::{Result, media};
use hanstat_reading_core::lang::Lang;
use std::path::Path;

const DAY: i64 = 86_400_000;

#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub cards: u32,
    pub reviews: u32,
    /// Files, only with a folder for them.
    pub media: u32,
}

/// The size all budgets are about.
pub const FULL: Size = Size {
    cards: 50_000,
    reviews: 1_000_000,
    media: 20_000,
};

/// xorshift64*.
struct Dice(u64);
impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 16) % n
    }
    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len() as u64) as usize]
    }
}

const ZH: [&str; 24] = [
    "忘掉",
    "下雨",
    "墙上",
    "收音机",
    "老歌",
    "店长",
    "杯子",
    "说话",
    "天亮",
    "车站",
    "便利店",
    "朋友",
    "昨天",
    "旅行",
    "计划",
    "图书馆",
    "窗户",
    "钥匙",
    "打开",
    "慢慢",
    "忽然",
    "安静",
    "热闹",
    "回家",
];
const JA: [&str; 24] = [
    "駅",
    "夕暮れ",
    "雨",
    "傘",
    "電車",
    "本",
    "読む",
    "食べる",
    "友達",
    "昨日",
    "旅行",
    "計画",
    "図書館",
    "窓",
    "鍵",
    "開ける",
    "静か",
    "急に",
    "賑やか",
    "帰る",
    "店長",
    "古い",
    "歌",
    "時計",
];
const KO: [&str; 24] = [
    "친구",
    "여행",
    "계획",
    "비",
    "집",
    "책",
    "읽다",
    "좋아하다",
    "어제",
    "도서관",
    "창문",
    "열쇠",
    "열다",
    "천천히",
    "갑자기",
    "조용하다",
    "역",
    "편의점",
    "노래",
    "시계",
    "점장",
    "컵",
    "말하다",
    "돌아가다",
];
const EN: [&str; 16] = [
    "to forget",
    "rain",
    "station",
    "friend",
    "quiet",
    "suddenly",
    "to open",
    "key",
    "window",
    "library",
    "plan",
    "journey",
    "yesterday",
    "song",
    "clock",
    "to return",
];

fn kinds() -> Vec<Kind> {
    let kind =
        |id: i64, name: &str, cloze: bool, fields: &[(&str, Role)], cards: &[(&str, &str)]| Kind {
            id: id << 20,
            name: name.into(),
            cloze,
            fields: fields.iter().map(|f| f.0.into()).collect(),
            roles: fields.iter().map(|f| f.1).collect(),
            templates: cards
                .iter()
                .enumerate()
                .map(|(i, c)| Template {
                    name: format!("Card {}", i + 1),
                    question: c.0.into(),
                    answer: c.1.into(),
                })
                .collect(),
            css: String::new(),
            look: Default::default(),
            original: serde_json::Value::Null,
            changed: 0,
        };
    let mined = [
        ("Expression", Role::Word),
        ("ExpressionReading", Role::Reading),
        ("MainDefinition", Role::Meaning),
        ("Sentence", Role::Sentence),
        ("Glossary", Role::Glossary),
        ("Picture", Role::Picture),
        ("SentenceAudio", Role::SentenceAudio),
        ("MiscInfo", Role::Notes),
    ];
    let word = "{{Expression}}";
    vec![
        kind(
            1,
            "Made-up mined",
            false,
            &mined,
            &[
                (word, "{{FrontSide}}{{MainDefinition}}"),
                ("{{MainDefinition}}", word),
            ],
        ),
        kind(
            2,
            "Made-up cloze",
            true,
            &[("Text", Role::Sentence), ("Extra", Role::Notes)],
            &[("{{cloze:Text}}", "{{cloze:Text}}{{Extra}}")],
        ),
    ]
}

fn note(dice: &mut Dice, id: i64, lang: Lang, cloze: bool) -> Note {
    let words = match lang {
        Lang::Ja => &JA,
        Lang::Ko => &KO,
        _ => &ZH,
    };
    let space = if lang == Lang::Ko { " " } else { "" };
    let word = dice.pick(words);
    let mut sentence = |marked: &str| {
        let before = [dice.pick(words), dice.pick(words)].join(space);
        let after = [dice.pick(words), dice.pick(words), dice.pick(words)].join(space);
        [&before, marked, &after].join(space) + if lang == Lang::Ko { "." } else { "。" }
    };
    let fields = if cloze {
        vec![sentence(&format!("{{{{c1::{word}}}}}")), String::new()]
    } else {
        let sentence = sentence(&format!("<b>{word}</b>"));
        let sense = |n: usize, m: &str| {
            format!("<li data-sc-content=\"sense\"><span class=\"tag\">{n}</span> {m}</li>")
        };
        let glossary: String = (1..=8).map(|n| sense(n, dice.pick(&EN))).collect();
        vec![
            word.to_owned(),
            format!("reading{}", dice.below(5000)),
            dice.pick(&EN).to_owned(),
            sentence,
            format!("<div class=\"yomitan-glossary\"><ol>{glossary}</ol></div>"),
            format!("<img src=\"{id}.jpg\">"),
            format!("[sound:{id}.mp3]"),
            format!("number{}", id >> 20),
        ]
    };
    let mut note = Note::new(kinds()[usize::from(cloze)].id, Some(lang), fields);
    note.id = id;
    note.guid = format!("sample-{id}");
    note.changed = id >> 20;
    note.tags = vec![format!("chapter::{}", dice.below(40)), "made-up".to_owned()];
    note
}

/// Fills an empty store. Cards are due around `now`, a tenth of them is new,
/// and a tenth of the reviews belongs to cards that are gone.
pub fn fill(store: &mut Store, size: Size, dir: Option<&Path>, now: i64) -> Result<()> {
    let mut dice = Dice(0x5EED);
    // As the app counts days: they don't begin at midnight.
    let today = Today::day_at(now, Rules::default().day_starts, |_| 0);
    let langs = [Lang::Zh, Lang::Ja, Lang::Ko];
    store.quietly(|act| {
        for kind in kinds() {
            act.put_kind(&kind)?;
        }
        let mut decks = vec![];
        for lang in langs {
            let top = act.add_deck(lang.name(), None, Some(lang))?;
            for part in 1..=4 {
                decks.push(
                    act.add_deck(&format!("Part {part}"), Some(top.id), Some(lang))?
                        .id,
                );
            }
        }
        let start = now - 1200 * DAY;
        let old = size.cards - size.cards / 10;
        let gone = old / 9;
        let mut reviews = Vec::with_capacity(size.reviews as usize);
        let mut n = 0u32;
        let mut previous: Option<i64> = None;
        for i in 0..size.cards + gone {
            let id = anki_id(start + i64::from(i)).unwrap_or(1);
            let there = i < size.cards;
            let of = decks[i as usize % decks.len()];
            let lang = langs[i as usize % decks.len() / 4];
            let mut card = Card::new(id, 0, of);
            (card.id, card.place, card.changed) = (id, i64::from(i), start);
            // Every fifth note has two cards, every twentieth is a cloze.
            if there {
                match previous.take() {
                    Some(note) if i % 5 == 1 => (card.note, card.ord) = (note, 1),
                    _ => {
                        let mut note = note(&mut dice, id, lang, i % 20 == 7);
                        if let (Some(dir), true) = (dir, i < size.media) {
                            let name = note.id.to_string() + ".jpg";
                            let bytes: Vec<u8> =
                                (0..512).flat_map(|_| dice.next().to_le_bytes()).collect();
                            note.media
                                .insert(name.clone(), media::put(act, dir, &name, &bytes)?.hash);
                        }
                        act.put_note_later(note)?;
                        previous = (i % 5 == 0).then_some(id);
                    }
                }
            }
            // Answers further and further apart, up to the last weeks.
            let new = there && i % 10 == 9;
            let of_all = u64::from(old + gone);
            let nth = u64::from(n) + 1;
            if !new {
                let count = (u64::from(size.reviews) * nth / of_all
                    - u64::from(size.reviews) * (nth - 1) / of_all)
                    as u32;
                n += 1;
                let last = i64::from(today) - dice.below(40) as i64;
                let first = last - 1 - dice.below(1000) as i64;
                let mut before = 0.0;
                let mut day = first;
                for k in 1..=count {
                    let far = f64::from(k) / f64::from(count);
                    let next = first + ((last - first) as f64 * far * far) as i64;
                    let forgot = dice.below(10) == 0;
                    let days = (next - day).max(0) as f64;
                    reviews.push(Review {
                        id: (day * DAY + 40_000_000 + dice.below(20_000_000) as i64) << 20
                            | i64::from(i % 1_000_000 + 1),
                        card: id,
                        day: day as i32,
                        how: if k == 1 { How::Learn } else { How::Review },
                        rating: if forgot { 1 } else { 3 },
                        took_ms: 2_000 + dice.below(12_000) as u32,
                        days_before: before,
                        days_after: days,
                        due_day: Some(next as i32),
                    });
                    card.lapses += u32::from(forgot);
                    (before, day) = (days, next);
                }
                if count > 0 {
                    let days = before.max(1.0);
                    card.reps = count;
                    card.last_at = reviews.last().map(|r| r.id >> 20);
                    card.days = days;
                    card.due_day =
                        Some(last as i32 + (days * (0.8 + dice.below(8) as f64 / 10.0)) as i32);
                    card.memory = Some(Memory {
                        stability: days,
                        difficulty: 1.0 + dice.below(90) as f64 / 10.0,
                        stability_fast: days / 3.0,
                    });
                }
            }
            if there {
                act.put_card(&card)?;
            }
        }
        reviews.sort_unstable_by_key(|r| r.id);
        for (i, r) in reviews.iter_mut().enumerate() {
            // Cards answered in the same millisecond.
            r.id = r.id >> 20 << 20 | (i as i64 % 1_000_000 + 1);
            act.put_review(r)?;
        }
        act.find_again()
    })
}

/// [`fill`] in memory, with everything around now.
pub fn small() -> Result<Store> {
    let mut store = Store::in_memory()?;
    fill(
        &mut store,
        Size {
            cards: 500,
            reviews: 5_000,
            media: 0,
        },
        None,
        now_ms(),
    )?;
    Ok(store)
}
