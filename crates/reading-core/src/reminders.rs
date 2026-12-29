//! Break reminders: pure state machine, settings, cat icon sets, mascot lines
//! and silent fallback texts shared by desktop and Android.

use crate::lang::Lang;
use crate::mascot;
use serde::{Deserialize, Deserializer, Serialize};

pub const MIN_MINUTES: u16 = 5;
pub const MAX_MINUTES: u16 = 120;
pub const STEP_MINUTES: u16 = 5;
pub const LINES_PER_KIND: usize = 3;

/// Maximum single-tick delta counted as continuous reading, matching
/// `SessionTimerCore::tick`. Longer gaps are treated as time away, less any
/// background Read aloud listening reported in `listened_ms`.
pub const MAX_TICK_MS: u64 = 10_000;
/// Five minutes without counted time restarts a clock.
pub const BREAK_RESET_MS: u64 = 5 * 60_000;
/// Minimum counted reading/listening time between two reminders.
pub const MIN_GAP_MS: u64 = 3 * 60_000;
/// All blockers must be clear for 3 seconds before a due reminder appears.
pub const CLEAR_DELAY_MS: u64 = 3_000;
/// Default visible duration for silent reminders (and minimum for mascot ones).
pub const DISPLAY_SECS: u64 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Eyes,
    Posture,
    Water,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Eyes, Kind::Posture, Kind::Water];

    pub const fn index(self) -> usize {
        match self {
            Kind::Eyes => 0,
            Kind::Posture => 1,
            Kind::Water => 2,
        }
    }

    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Kind::Eyes),
            1 => Some(Kind::Posture),
            2 => Some(Kind::Water),
            _ => None,
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Kind::Eyes => "eyes",
            Kind::Posture => "posture",
            Kind::Water => "water",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Kind::Eyes => "Rest your eyes",
            Kind::Posture => "Check your posture",
            Kind::Water => "Drink water",
        }
    }

    pub const fn default_minutes(self) -> u16 {
        match self {
            Kind::Eyes => 20,
            Kind::Posture => 30,
            Kind::Water => 60,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReminderCat {
    #[default]
    Ginger,
    Tuxedo,
    Calico,
}

impl ReminderCat {
    pub const ALL: [ReminderCat; 3] = [
        ReminderCat::Ginger,
        ReminderCat::Tuxedo,
        ReminderCat::Calico,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            ReminderCat::Ginger => "ginger",
            ReminderCat::Tuxedo => "tuxedo",
            ReminderCat::Calico => "calico",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            ReminderCat::Ginger => "Ginger",
            ReminderCat::Tuxedo => "Tuxedo",
            ReminderCat::Calico => "Calico",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "ginger" => Some(ReminderCat::Ginger),
            "tuxedo" => Some(ReminderCat::Tuxedo),
            "calico" => Some(ReminderCat::Calico),
            _ => None,
        }
    }
}

fn de_reminder_cat_or_default<'de, D>(deserializer: D) -> Result<ReminderCat, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<String>::deserialize(deserializer)?;
    Ok(raw
        .as_deref()
        .and_then(ReminderCat::from_id)
        .unwrap_or_default())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Every {
    pub on: bool,
    pub minutes: u16,
}

impl Default for Every {
    fn default() -> Self {
        Self {
            on: true,
            minutes: 20,
        }
    }
}

impl Every {
    pub const fn new(on: bool, minutes: u16) -> Self {
        Self { on, minutes }
    }

    pub const fn clamped_minutes(self) -> u16 {
        if self.minutes < MIN_MINUTES {
            MIN_MINUTES
        } else if self.minutes > MAX_MINUTES {
            MAX_MINUTES
        } else {
            self.minutes
        }
    }

    pub const fn interval_ms(self) -> u64 {
        self.clamped_minutes() as u64 * 60_000
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    pub aloud: bool,
    #[serde(deserialize_with = "de_reminder_cat_or_default")]
    pub cat: ReminderCat,
    pub every: [Every; 3],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on: false,
            aloud: true,
            cat: ReminderCat::Ginger,
            every: [
                Every::new(true, Kind::Eyes.default_minutes()),
                Every::new(true, Kind::Posture.default_minutes()),
                Every::new(true, Kind::Water.default_minutes()),
            ],
        }
    }
}

impl Settings {
    pub const fn every(&self, kind: Kind) -> Every {
        self.every[kind.index()]
    }

    pub fn every_mut(&mut self, kind: Kind) -> &mut Every {
        &mut self.every[kind.index()]
    }

    pub fn normalized(mut self) -> Self {
        for e in &mut self.every {
            e.minutes = e.clamped_minutes();
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now {
    /// Monotonic clock that keeps advancing during sleep (e.g. elapsed realtime).
    pub ms: u64,
    /// Reading timer, comic clock or Read aloud counted with 夜读 in front.
    pub reading: bool,
    /// Read aloud heard out of sight (background / screen off) since the last tick.
    pub listened_ms: u64,
    /// Time rewound by the reading timer on idle pause since the last tick.
    pub taken_back_ms: u64,
    /// True when no popup, menu, panel, selection, drag, speech, celebration or
    /// background state is in the way.
    pub free: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reminder {
    pub kind: Kind,
    pub line: usize,
}

#[derive(Clone, Debug, Default)]
struct KindClock {
    elapsed_ms: u64,
    away_ms: u64,
    due_since_ms: Option<u64>,
    bag: Vec<usize>,
    last_line: Option<usize>,
}

impl KindClock {
    fn reset_timing(&mut self) {
        self.elapsed_ms = 0;
        self.away_ms = 0;
        self.due_since_ms = None;
    }
}

#[derive(Clone, Debug)]
pub struct Clock {
    last_ms: Option<u64>,
    kinds: [KindClock; 3],
    clear_since_ms: Option<u64>,
    gap_active: bool,
    reading_since_shown_ms: u64,
    preview_next: usize,
    seed: u64,
}

impl Default for Clock {
    fn default() -> Self {
        Self::new(0x9e37_79b9_7f4a_7c15)
    }
}

impl Clock {
    pub fn new(seed: u64) -> Self {
        Self {
            last_ms: None,
            kinds: [
                KindClock::default(),
                KindClock::default(),
                KindClock::default(),
            ],
            clear_since_ms: None,
            gap_active: false,
            reading_since_shown_ms: 0,
            preview_next: 0,
            seed: if seed == 0 {
                0x9e37_79b9_7f4a_7c15
            } else {
                seed
            },
        }
    }

    /// Current accumulated reading/listening time for `kind`, in milliseconds.
    pub fn elapsed_ms(&self, kind: Kind) -> u64 {
        self.kinds[kind.index()].elapsed_ms
    }

    fn next_rand(&mut self) -> u64 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed = x;
        x
    }

    fn next_line(&mut self, kind: Kind) -> usize {
        let idx = kind.index();
        if self.kinds[idx].bag.is_empty() {
            let mut items = vec![0usize, 1, 2];
            for i in (1..items.len()).rev() {
                let j = (self.next_rand() as usize) % (i + 1);
                items.swap(i, j);
            }
            if items.last().copied() == self.kinds[idx].last_line && items.len() > 1 {
                let last_idx = items.len() - 1;
                items.swap(0, last_idx);
            }
            self.kinds[idx].bag = items;
        }
        let picked = self.kinds[idx].bag.pop().unwrap_or(0);
        self.kinds[idx].last_line = Some(picked);
        picked
    }

    /// Cycle through Eyes -> Posture -> Water with a non-repeating line without
    /// altering elapsed reading clocks.
    pub fn preview(&mut self) -> Reminder {
        let kind = Kind::from_index(self.preview_next % 3).unwrap_or(Kind::Eyes);
        self.preview_next = (self.preview_next + 1) % 3;
        let line = self.next_line(kind);
        Reminder { kind, line }
    }

    pub fn tick(&mut self, now: Now, s: &Settings) -> Option<Reminder> {
        let prev_ms = self.last_ms.replace(now.ms);

        if !s.on {
            for k in &mut self.kinds {
                k.reset_timing();
            }
            self.clear_since_ms = None;
            self.gap_active = false;
            self.reading_since_shown_ms = 0;
            return None;
        }

        let dt = prev_ms.map_or(0, |prev| now.ms.saturating_sub(prev));
        let is_long_gap = prev_ms.is_some() && dt > MAX_TICK_MS;

        // Track how long blockers have been continuously clear.
        if !now.free {
            self.clear_since_ms = None;
        } else if is_long_gap {
            // App was asleep or in the background across the gap, so start the
            // 3-second clear window fresh now that it is back in front and free.
            self.clear_since_ms = Some(now.ms);
        } else if self.clear_since_ms.is_none() {
            self.clear_since_ms = Some(now.ms);
        }

        // Apply idle rewind first: take back the idle minutes and treat them as
        // time away.
        if now.taken_back_ms > 0 {
            self.reading_since_shown_ms = self
                .reading_since_shown_ms
                .saturating_sub(now.taken_back_ms);
            for kind in Kind::ALL {
                let kc = &mut self.kinds[kind.index()];
                kc.elapsed_ms = kc.elapsed_ms.saturating_sub(now.taken_back_ms);
                kc.away_ms = kc.away_ms.saturating_add(now.taken_back_ms);
                if kc.away_ms >= BREAK_RESET_MS {
                    kc.reset_timing();
                } else if kc.elapsed_ms < s.every(kind).interval_ms() {
                    kc.due_since_ms = None;
                }
            }
        }

        // Foreground reading counts up to MAX_TICK_MS per tick.
        let eyes_add = if now.reading && !is_long_gap {
            dt.saturating_sub(now.listened_ms)
        } else {
            0
        };
        let eyes_uncounted = dt.saturating_sub(eyes_add);

        // Background Read aloud counts for Posture and Water, even across a long
        // gap (e.g. screen off while listening).
        let body_add = if now.reading && !is_long_gap {
            dt.max(now.listened_ms)
        } else {
            now.listened_ms
        };
        let body_uncounted = dt.saturating_sub(body_add);

        // Advance the 3-minute cooldown since the last shown reminder.
        let any_counted = eyes_add.max(body_add);
        if self.gap_active && any_counted > 0 && dt.saturating_sub(any_counted) < BREAK_RESET_MS {
            self.reading_since_shown_ms = self.reading_since_shown_ms.saturating_add(any_counted);
            if self.reading_since_shown_ms >= MIN_GAP_MS {
                self.gap_active = false;
            }
        }

        let mut all_reset = true;
        for kind in Kind::ALL {
            let cfg = s.every(kind);
            let kc = &mut self.kinds[kind.index()];
            if !cfg.on {
                kc.reset_timing();
                continue;
            }
            let (add_ms, uncounted_ms) = match kind {
                Kind::Eyes => (eyes_add, eyes_uncounted),
                Kind::Posture | Kind::Water => (body_add, body_uncounted),
            };

            if add_ms == 0 {
                kc.away_ms = kc.away_ms.saturating_add(uncounted_ms);
                if kc.away_ms >= BREAK_RESET_MS {
                    kc.reset_timing();
                }
            } else if uncounted_ms >= BREAK_RESET_MS {
                kc.reset_timing();
            } else {
                kc.elapsed_ms = kc.elapsed_ms.saturating_add(add_ms);
                kc.away_ms = uncounted_ms;
            }

            if kc.elapsed_ms > 0 {
                all_reset = false;
            }

            let interval = cfg.interval_ms();
            if kc.elapsed_ms >= interval {
                let overshoot = kc.elapsed_ms - interval;
                kc.due_since_ms
                    .get_or_insert_with(|| now.ms.saturating_sub(overshoot));
            } else {
                kc.due_since_ms = None;
            }
        }

        if all_reset {
            self.gap_active = false;
            self.reading_since_shown_ms = 0;
        }

        // Check whether we may show a due reminder now.
        if self.gap_active {
            return None;
        }
        let clear_since = self.clear_since_ms?;
        if now.ms.saturating_sub(clear_since) < CLEAR_DELAY_MS {
            return None;
        }

        // Pick the due kind that waited longest (smallest `due_since_ms`),
        // breaking ties by longer interval, then by Kind order.
        let mut best: Option<(Kind, u64, u64)> = None;
        for kind in Kind::ALL {
            let cfg = s.every(kind);
            if !cfg.on {
                continue;
            }
            let Some(due_since) = self.kinds[kind.index()].due_since_ms else {
                continue;
            };
            let interval = cfg.interval_ms();
            let replace = match best {
                None => true,
                Some((best_kind, best_due, best_interval)) => {
                    due_since < best_due
                        || (due_since == best_due
                            && (interval > best_interval
                                || (interval == best_interval && kind.index() < best_kind.index())))
                }
            };
            if replace {
                best = Some((kind, due_since, interval));
            }
        }

        let (chosen, _, _) = best?;
        let kc = &mut self.kinds[chosen.index()];
        kc.elapsed_ms = 0;
        kc.away_ms = 0;
        kc.due_since_ms = None;

        self.gap_active = true;
        self.reading_since_shown_ms = 0;

        let line = self.next_line(chosen);
        Some(Reminder { kind: chosen, line })
    }
}

/// Spoken/bubble text for `design`, `kind` and 0-based `line` (`0..3`).
pub fn line_text(design: u8, kind: Kind, line: usize) -> &'static str {
    let l = line % LINES_PER_KIND;
    let lang = mascot::design_lang(design);
    let table: &[[&str; LINES_PER_KIND]; 3] = match lang {
        Lang::Zh => &ZH_LINES,
        Lang::Ja => &JA_LINES,
        Lang::Ko => &KO_LINES,
        Lang::En => &EN_LINES,
        Lang::Es => &ES_LINES,
        Lang::De => &DE_LINES,
        Lang::Fr => &FR_LINES,
        Lang::Id => &ID_LINES,
    };
    table[kind.index()][l]
}

/// Canonical clip stem without extension, e.g. `"ko-male-eyes-1"`.
pub fn clip_name(design: u8, kind: Kind, line: usize) -> String {
    let lang = mascot::design_lang(design).tag();
    let gender = if mascot::is_female(design) {
        "female"
    } else {
        "male"
    };
    let num = (line % LINES_PER_KIND) + 1;
    format!("{lang}-{gender}-{}-{num}", kind.id())
}

/// Silent message text shown when the mascot is off or on E-Ink.
pub const fn plain_text(kind: Kind) -> &'static str {
    match kind {
        Kind::Eyes => "Rest your eyes: look into the distance for 20 seconds.",
        Kind::Posture => "Check your posture: sit up and relax your shoulders.",
        Kind::Water => "Time for some water.",
    }
}

const ZH_LINES: [[&str; LINES_PER_KIND]; 3] = [
    [
        "看看远处，让眼睛歇一会儿吧。",
        "眼睛累了吧？往窗外看一看。",
        "眨眨眼，往远处看看，休息二十秒吧。",
    ],
    [
        "坐直一点，别驼背哦。",
        "放松肩膀，换个姿势吧。",
        "站起来伸个懒腰吧！",
    ],
    [
        "该喝水啦！",
        "读了这么久，喝口水吧。",
        "渴了吗？去倒杯水吧。",
    ],
];

const JA_LINES: [[&str; LINES_PER_KIND]; 3] = [
    [
        "遠くを見て、目を休めようね。",
        "目が疲れてない？窓の外を見てみよう。",
        "まばたきして、二十秒だけ遠くを見よう。",
    ],
    [
        "背筋を伸ばそう。猫背になってるかも。",
        "肩の力を抜いて、姿勢を変えてみよう。",
        "立ち上がって、ぐっと伸びをしよう！",
    ],
    [
        "お水を飲む時間だよ！",
        "ずっと読んでるね。少しお水を飲もう。",
        "喉、渇いてない？お水を飲もう。",
    ],
];

const KO_LINES: [[&str; LINES_PER_KIND]; 3] = [
    [
        "잠깐 먼 곳을 보면서 눈을 쉬게 해 줘요.",
        "눈이 피곤하죠? 창밖을 잠깐 봐요.",
        "눈을 깜빡이고 이십 초만 멀리 바라봐요.",
    ],
    [
        "허리를 쭉 펴고 앉아 봐요.",
        "어깨 힘을 빼고 자세를 바꿔 봐요.",
        "일어나서 기지개를 쭉 켜 봐요!",
    ],
    [
        "물 마실 시간이에요!",
        "오래 읽었으니 물 한 모금 마셔요.",
        "목마르지 않아요? 물 한 잔 마셔요.",
    ],
];

const EN_LINES: [[&str; LINES_PER_KIND]; 3] = [
    [
        "Look into the distance and rest your eyes.",
        "Tired eyes? Have a look out the window.",
        "Blink a few times, then look far away for twenty seconds.",
    ],
    [
        "Sit up straight, no slouching!",
        "Relax your shoulders and adjust your posture.",
        "Stand up and have a good stretch!",
    ],
    [
        "Time for some water!",
        "You've been reading for a while. Have a sip of water.",
        "Thirsty? Go grab a glass of water.",
    ],
];

const ES_LINES: [[&str; LINES_PER_KIND]; 3] = [
    [
        "Mira a lo lejos y descansa la vista.",
        "¿Ojos cansados? Mira un rato por la ventana.",
        "Parpadea un poco y mira a lo lejos veinte segundos.",
    ],
    [
        "Endereza la espalda, ¡sin encorvarte!",
        "Relaja los hombros y cambia de postura.",
        "¡Levántate y estírate un poco!",
    ],
    [
        "¡Hora de beber agua!",
        "Llevas un buen rato leyendo. Bebe un poco de agua.",
        "¿Tienes sed? Toma un vaso de agua.",
    ],
];

const DE_LINES: [[&str; LINES_PER_KIND]; 3] = [
    [
        "Schau in die Ferne und gönn deinen Augen eine Pause.",
        "Müde Augen? Schau mal aus dem Fenster.",
        "Blinzle ein paar Mal und schau zwanzig Sekunden in die Ferne.",
    ],
    [
        "Rücken gerade, nicht krumm sitzen!",
        "Lass die Schultern locker und setz dich mal anders hin.",
        "Steh auf und streck dich mal richtig!",
    ],
    [
        "Zeit für einen Schluck Wasser!",
        "Du liest schon eine Weile. Trink doch etwas Wasser.",
        "Durstig? Hol dir ein Glas Wasser.",
    ],
];

const FR_LINES: [[&str; LINES_PER_KIND]; 3] = [
    [
        "Regarde au loin et repose tes yeux.",
        "Les yeux fatigués ? Regarde un peu par la fenêtre.",
        "Cligne des yeux et regarde au loin vingt secondes.",
    ],
    [
        "Redresse-toi, le dos bien droit !",
        "Relâche les épaules et change de position.",
        "Lève-toi et étire-toi un bon coup !",
    ],
    [
        "C'est l'heure de boire un peu d'eau !",
        "Tu lis depuis un moment. Bois une gorgée d'eau.",
        "Tu as soif ? Va te chercher un verre d'eau.",
    ],
];

pub const ID_LINES: [[&str; LINES_PER_KIND]; 3] = [
    [
        "Sudah waktunya rehat sebentar—alihkan pandangan ke kejauhan dulu ya.",
        "Mata juga butuh jeda. Tutup sebentar selama dua puluh detik.",
        "Kamu sudah fokus cukup lama—ambil jeda singkat dulu ya.",
    ],
    [
        "Istirahat sejenak! Regangkan bahu dan kedipkan mata beberapa kali.",
        "Berdiri dan berjalan sebentar, lalu kembali lagi kalau sudah nyaman.",
        "Regangkan leher dan tangan, bacaannya tidak akan ke mana-mana.",
    ],
    [
        "Minum air dulu yuk, biar tetap segar saat lanjut membaca.",
        "Rehat sebentar sambil minum air membantu ingatan mengendapkan kata-kata baru.",
        "Istirahat sejenak dan minum segelas air, nanti lanjut lagi dengan kepala yang lebih ringan.",
    ],
];

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60_000;
    const SEC: u64 = 1_000;

    fn enabled_settings() -> Settings {
        Settings {
            on: true,
            ..Settings::default()
        }
    }

    fn advance(
        clock: &mut Clock,
        t: &mut u64,
        secs: u64,
        reading: bool,
        free: bool,
        s: &Settings,
    ) -> Vec<(u64, Reminder)> {
        let mut fired = Vec::new();
        for _ in 0..secs {
            *t += SEC;
            if let Some(r) = clock.tick(
                Now {
                    ms: *t,
                    reading,
                    listened_ms: 0,
                    taken_back_ms: 0,
                    free,
                },
                s,
            ) {
                fired.push((*t, r));
            }
        }
        fired
    }

    #[test]
    fn default_intervals_fire_at_20_30_60_minutes() {
        let s = enabled_settings();
        let mut clock = Clock::new(1);
        let mut t = 0;
        // Initial tick at t=0.
        assert!(
            clock
                .tick(
                    Now {
                        ms: t,
                        reading: true,
                        free: true,
                        ..Default::default()
                    },
                    &s
                )
                .is_none()
        );

        // 19m59s: nothing yet.
        assert!(advance(&mut clock, &mut t, 20 * 60 - 1, true, true, &s).is_empty());
        // 20m00s: Eyes fires.
        let f1 = advance(&mut clock, &mut t, 1, true, true, &s);
        assert_eq!(f1.len(), 1);
        assert_eq!(f1[0].1.kind, Kind::Eyes);

        // 30m00s: Posture fires.
        let f2 = advance(&mut clock, &mut t, 10 * 60, true, true, &s);
        assert_eq!(f2.len(), 1);
        assert_eq!(f2[0].0, 30 * MIN);
        assert_eq!(f2[0].1.kind, Kind::Posture);

        // 40m00s: Eyes fires again.
        let f3 = advance(&mut clock, &mut t, 10 * 60, true, true, &s);
        assert_eq!(f3.len(), 1);
        assert_eq!(f3[0].0, 40 * MIN);
        assert_eq!(f3[0].1.kind, Kind::Eyes);

        // 60m00s: Eyes (20m), Posture (30m) and Water (60m) are all due together.
        // Same wait time -> longer interval wins: Water (60m), then Posture (30m)
        // 3 min later, then Eyes (20m) 3 min after that.
        let f4 = advance(&mut clock, &mut t, 20 * 60, true, true, &s);
        assert_eq!(f4.len(), 1);
        assert_eq!(f4[0].0, 60 * MIN);
        assert_eq!(f4[0].1.kind, Kind::Water);

        // Next 2m59s: gap blocks Posture & Eyes.
        assert!(advance(&mut clock, &mut t, 3 * 60 - 1, true, true, &s).is_empty());
        // At 63m00s: Posture fires.
        let f5 = advance(&mut clock, &mut t, 1, true, true, &s);
        assert_eq!(f5.len(), 1);
        assert_eq!(f5[0].0, 63 * MIN);
        assert_eq!(f5[0].1.kind, Kind::Posture);

        // Next 2m59s: gap blocks Eyes.
        assert!(advance(&mut clock, &mut t, 3 * 60 - 1, true, true, &s).is_empty());
        // At 66m00s: Eyes fires.
        let f6 = advance(&mut clock, &mut t, 1, true, true, &s);
        assert_eq!(f6.len(), 1);
        assert_eq!(f6[0].0, 66 * MIN);
        assert_eq!(f6[0].1.kind, Kind::Eyes);
    }

    #[test]
    fn longest_waiting_due_kind_beats_longer_interval() {
        let mut s = enabled_settings();
        s.every[Kind::Eyes.index()] = Every::new(true, 10);
        s.every[Kind::Posture.index()] = Every::new(true, 15);
        s.every[Kind::Water.index()] = Every::new(false, 60);

        let mut clock = Clock::new(2);
        let mut t = 0;
        clock.tick(
            Now {
                ms: t,
                reading: true,
                free: false,
                ..Default::default()
            },
            &s,
        );
        // Read 16 minutes while blocked: Eyes became due at 10m, Posture at 15m.
        assert!(advance(&mut clock, &mut t, 16 * 60, true, false, &s).is_empty());

        // Clear blockers for 2s -> still waiting.
        assert!(advance(&mut clock, &mut t, 3, true, true, &s).is_empty());
        // 4th free tick reaches 3s after first free tick -> Eyes fires first!
        let fired = advance(&mut clock, &mut t, 1, true, true, &s);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].1.kind, Kind::Eyes);

        // 3 minutes later, Posture fires.
        assert!(advance(&mut clock, &mut t, 3 * 60 - 1, true, true, &s).is_empty());
        let fired2 = advance(&mut clock, &mut t, 1, true, true, &s);
        assert_eq!(fired2.len(), 1);
        assert_eq!(fired2[0].1.kind, Kind::Posture);
    }

    #[test]
    fn waits_for_three_clear_seconds_and_never_piles_up() {
        let mut s = enabled_settings();
        s.every[Kind::Eyes.index()] = Every::new(true, 5);
        s.every[Kind::Posture.index()] = Every::new(false, 30);
        s.every[Kind::Water.index()] = Every::new(false, 60);

        let mut clock = Clock::new(3);
        let mut t = 0;
        clock.tick(
            Now {
                ms: t,
                reading: true,
                free: false,
                ..Default::default()
            },
            &s,
        );

        // Read 12 minutes while blocked (more than 2x the 5-min interval).
        assert!(advance(&mut clock, &mut t, 12 * 60, true, false, &s).is_empty());

        // Clear for 2s then blocked again -> resets 3s wait.
        assert!(advance(&mut clock, &mut t, 3, true, true, &s).is_empty());
        assert!(advance(&mut clock, &mut t, 1, true, false, &s).is_empty());
        assert!(advance(&mut clock, &mut t, 3, true, true, &s).is_empty());
        // One more clear second -> fires once.
        let fired = advance(&mut clock, &mut t, 1, true, true, &s);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].1.kind, Kind::Eyes);

        // Must wait a full fresh 5 minutes (no piled-up second Eyes reminder).
        assert!(advance(&mut clock, &mut t, 5 * 60 - 1, true, true, &s).is_empty());
        let fired2 = advance(&mut clock, &mut t, 1, true, true, &s);
        assert_eq!(fired2.len(), 1);
        assert_eq!(fired2[0].1.kind, Kind::Eyes);
    }

    #[test]
    fn five_minute_break_resets_all_clocks() {
        let mut s = enabled_settings();
        s.every[Kind::Eyes.index()] = Every::new(true, 10);
        s.every[Kind::Posture.index()] = Every::new(true, 20);
        s.every[Kind::Water.index()] = Every::new(true, 30);

        let mut clock = Clock::new(4);
        let mut t = 0;
        clock.tick(
            Now {
                ms: t,
                reading: true,
                free: true,
                ..Default::default()
            },
            &s,
        );

        // Read 9 minutes.
        assert!(advance(&mut clock, &mut t, 9 * 60, true, true, &s).is_empty());
        // Pause 4m59s -> does NOT reset.
        assert!(advance(&mut clock, &mut t, 5 * 60 - 1, false, true, &s).is_empty());
        assert_eq!(clock.elapsed_ms(Kind::Eyes), 9 * MIN);

        // Resume reading 30s -> resets away streak, total 9m30s.
        assert!(advance(&mut clock, &mut t, 30, true, true, &s).is_empty());
        assert_eq!(clock.elapsed_ms(Kind::Eyes), 9 * MIN + 30 * SEC);

        // Now take a full 5-minute break -> resets all clocks.
        assert!(advance(&mut clock, &mut t, 5 * 60, false, true, &s).is_empty());
        for kind in Kind::ALL {
            assert_eq!(clock.elapsed_ms(kind), 0);
        }

        // Must read a full 10 minutes before Eyes fires.
        assert!(advance(&mut clock, &mut t, 10 * 60 - 1, true, true, &s).is_empty());
        let f = advance(&mut clock, &mut t, 1, true, true, &s);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].1.kind, Kind::Eyes);
    }

    #[test]
    fn idle_time_taken_back_rewinds_and_counts_as_away() {
        let mut s = enabled_settings();
        s.every[Kind::Eyes.index()] = Every::new(true, 10);
        s.every[Kind::Posture.index()] = Every::new(false, 30);
        s.every[Kind::Water.index()] = Every::new(false, 60);

        let mut clock = Clock::new(5);
        let mut t = 0;
        clock.tick(
            Now {
                ms: t,
                reading: true,
                free: true,
                ..Default::default()
            },
            &s,
        );

        // Read 8 minutes, then idle pause rewinds 3 minutes (< 5 min break).
        assert!(advance(&mut clock, &mut t, 8 * 60, true, true, &s).is_empty());
        t += SEC;
        assert!(
            clock
                .tick(
                    Now {
                        ms: t,
                        reading: false,
                        taken_back_ms: 3 * MIN,
                        free: true,
                        ..Default::default()
                    },
                    &s
                )
                .is_none()
        );
        assert_eq!(clock.elapsed_ms(Kind::Eyes), 5 * MIN);

        // Staying away 2 more minutes reaches 5m total away -> resets to 0.
        assert!(advance(&mut clock, &mut t, 2 * 60, false, true, &s).is_empty());
        assert_eq!(clock.elapsed_ms(Kind::Eyes), 0);

        // Also check: idle rewind >= 5 minutes resets immediately.
        assert!(advance(&mut clock, &mut t, 9 * 60, true, true, &s).is_empty());
        t += SEC;
        assert!(
            clock
                .tick(
                    Now {
                        ms: t,
                        reading: false,
                        taken_back_ms: 6 * MIN,
                        free: true,
                        ..Default::default()
                    },
                    &s
                )
                .is_none()
        );
        assert_eq!(clock.elapsed_ms(Kind::Eyes), 0);
    }

    #[test]
    fn sleep_gap_counts_as_away_and_resets_after_five_minutes() {
        let mut s = enabled_settings();
        s.every[Kind::Eyes.index()] = Every::new(true, 10);

        let mut clock = Clock::new(6);
        let mut t = 0;
        clock.tick(
            Now {
                ms: t,
                reading: true,
                free: true,
                ..Default::default()
            },
            &s,
        );
        assert!(advance(&mut clock, &mut t, 8 * 60, true, true, &s).is_empty());

        // Short 2-minute sleep gap does not count as reading and does not reset.
        t += 2 * MIN;
        assert!(
            clock
                .tick(
                    Now {
                        ms: t,
                        reading: true,
                        free: true,
                        ..Default::default()
                    },
                    &s
                )
                .is_none()
        );
        assert_eq!(clock.elapsed_ms(Kind::Eyes), 8 * MIN);

        // 5-minute sleep gap resets all clocks.
        t += 5 * MIN;
        assert!(
            clock
                .tick(
                    Now {
                        ms: t,
                        reading: true,
                        free: true,
                        ..Default::default()
                    },
                    &s
                )
                .is_none()
        );
        assert_eq!(clock.elapsed_ms(Kind::Eyes), 0);
    }

    #[test]
    fn background_listening_counts_for_posture_and_water_only() {
        let mut s = enabled_settings();
        s.every[Kind::Eyes.index()] = Every::new(true, 10);
        s.every[Kind::Posture.index()] = Every::new(true, 15);
        s.every[Kind::Water.index()] = Every::new(true, 25);

        let mut clock = Clock::new(7);
        let mut t = 0;
        clock.tick(
            Now {
                ms: t,
                reading: true,
                free: true,
                ..Default::default()
            },
            &s,
        );
        // 8 minutes of foreground reading.
        assert!(advance(&mut clock, &mut t, 8 * 60, true, true, &s).is_empty());
        assert_eq!(clock.elapsed_ms(Kind::Eyes), 8 * MIN);
        assert_eq!(clock.elapsed_ms(Kind::Posture), 8 * MIN);
        assert_eq!(clock.elapsed_ms(Kind::Water), 8 * MIN);

        // Screen off for 10 minutes while listening to Read aloud.
        t += 10 * MIN;
        assert!(
            clock
                .tick(
                    Now {
                        ms: t,
                        reading: true,
                        listened_ms: 10 * MIN,
                        taken_back_ms: 0,
                        free: true,
                    },
                    &s
                )
                .is_none()
        );
        // Eyes had 10m away -> reset. Posture & Water gained 10m -> 18m total.
        assert_eq!(clock.elapsed_ms(Kind::Eyes), 0);
        assert_eq!(clock.elapsed_ms(Kind::Posture), 18 * MIN);
        assert_eq!(clock.elapsed_ms(Kind::Water), 18 * MIN);

        // After returning, wait 3 clear seconds -> Posture (due at 15m) fires.
        assert!(advance(&mut clock, &mut t, 2, true, true, &s).is_empty());
        let f = advance(&mut clock, &mut t, 1, true, true, &s);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].1.kind, Kind::Posture);
    }

    #[test]
    fn no_line_twice_running_and_every_design_has_nine_texts() {
        let mut clock = Clock::new(8);
        let mut prev = [None; 3];
        for _ in 0..60 {
            let r = clock.preview();
            assert!(r.line < LINES_PER_KIND);
            assert_ne!(prev[r.kind.index()], Some(r.line));
            prev[r.kind.index()] = Some(r.line);
        }

        for design in 1..=mascot::DESIGNS {
            for kind in Kind::ALL {
                for line in 0..LINES_PER_KIND {
                    let text = line_text(design, kind, line);
                    assert!(
                        !text.is_empty(),
                        "empty text for design {design} {kind:?} {line}"
                    );
                    let clip = clip_name(design, kind, line);
                    assert!(
                        clip.ends_with(&format!("-{}-{}", kind.id(), line + 1)),
                        "unexpected clip {clip}"
                    );
                }
            }
        }
        // Wang Lin uses Chinese male voice.
        assert_eq!(clip_name(8, Kind::Eyes, 0), "zh-male-eyes-1");
        assert_eq!(clip_name(19, Kind::Eyes, 0), "ko-male-eyes-1");
        assert_eq!(clip_name(22, Kind::Water, 2), "ko-female-water-3");
    }

    #[test]
    fn cat_id_round_trip_defaults_and_preserves_elapsed_time() {
        assert_eq!(Settings::default().cat, ReminderCat::Ginger);
        for cat in ReminderCat::ALL {
            assert_eq!(ReminderCat::from_id(cat.id()), Some(cat));
        }
        assert_eq!(ReminderCat::from_id(""), None);
        assert_eq!(ReminderCat::from_id("siamese"), None);

        // Missing or unknown JSON cat falls back to Ginger.
        let missing: Settings = serde_json::from_str(r#"{"on":true}"#).unwrap();
        assert_eq!(missing.cat, ReminderCat::Ginger);
        let unknown: Settings = serde_json::from_str(r#"{"on":true,"cat":"unknown"}"#).unwrap();
        assert_eq!(unknown.cat, ReminderCat::Ginger);

        // Changing cat preserves elapsed time.
        let mut s = enabled_settings();
        let mut clock = Clock::new(9);
        let mut t = 0;
        clock.tick(
            Now {
                ms: t,
                reading: true,
                free: true,
                ..Default::default()
            },
            &s,
        );
        assert!(advance(&mut clock, &mut t, 5 * 60, true, true, &s).is_empty());
        assert_eq!(clock.elapsed_ms(Kind::Eyes), 5 * MIN);

        s.cat = ReminderCat::Tuxedo;
        assert!(advance(&mut clock, &mut t, 60, true, true, &s).is_empty());
        assert_eq!(clock.elapsed_ms(Kind::Eyes), 6 * MIN);
    }
}
