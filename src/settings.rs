//! Settings that apply everywhere, from the Settings window (⚙): `settings.json` in
//! [`crate::models::app_dir`].

use crate::extract::InputOptions;
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::theme::CatppuccinDark;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A language's reading speed as set in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LangSpeed {
    /// Characters (the language's count unit) a minute.
    pub cpm: f32,
    /// Use `cpm` instead of the speed measured in the reader.
    #[serde(default)]
    pub by_hand: bool,
}
use std::path::{Path, PathBuf};

/// Manual book series override stored in `settings.json` (Decision D6: keeps
/// manual overrides durable across re-analyses without modifying `history/row.rs`
/// or forcing a one-time Library re-analysis).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookSeriesOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_index_tenths: Option<u32>,
    #[serde(default)]
    pub updated_at: u64,
}

/// An author the user typed; empty for none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookAuthor {
    pub author: String,
    /// Unix milliseconds.
    pub updated_at: u64,
}

/// What the comic reader keeps for all comics; the rest is each comic's own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComicsReader {
    /// `hanstat_comics::pages::Fit` by its tag.
    pub fit: String,
    /// A strip's width, in its usual one.
    pub strip_zoom: f32,
    /// Mark the words the user does not know.
    pub words: bool,
    /// The language of the last comic, for one that does not say.
    pub lang: Option<String>,
}

impl Default for ComicsReader {
    fn default() -> Self {
        Self {
            fit: "page".to_owned(),
            strip_zoom: 1.0,
            words: true,
            lang: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Language selected in this profile's Library.
    pub library_korean: bool,
    /// The Library's language; older files have only `library_korean`,
    /// which is still written ([`Settings::library_lang`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library_lang: Option<Lang>,
    /// The Books table's sort: a column's `HistCol::key`
    /// ([`crate::library_columns`]); `None`: most recently analysed first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library_sort: Option<String>,
    /// The sort runs smallest/oldest/A first.
    pub library_sort_asc: bool,
    /// The Books table's read-status filter. `None` until picked: then the
    /// "not read" filter of the Read column, as builds before 2026.12.09 set
    /// it in the columns file, is used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library_read: Option<ReadFilter>,
    /// Overrides keyed by the original bytes' library ID.
    pub book_inputs: BTreeMap<String, InputOptions>,
    /// Per-book Chinese segmenter overrides (`"jieba"` or `"ltp"`; absent = global default).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_segmenters: BTreeMap<String, String>,
    /// Rate the writing style of Chinese books with a local language model
    /// ([`crate::style`]) and count it toward their difficulty and the
    /// reading path.
    pub writing_style: bool,
    /// Percentage points of running words known that one point of writing
    /// style counts for ([`crate::style::target_offset`]).
    pub style_weight: f32,
    /// Leave words that occur only once in a book out of its known-word
    /// shares, difficulty and the reading path
    /// ([`crate::anki::BookCoverage::compute`], [`crate::plan::Library::build`]).
    pub skip_hapax: bool,
    /// Review book-specific names and surviving non-dictionary tokens with the
    /// local Qwen3.5-4B language model ([`crate::seg_llm`]).
    pub llm_segmentation: bool,
    /// Default reading speeds, for the Library and each book's Overview (where
    /// a book's speed can be changed on its own to try another).
    /// Characters per minute. Used when `cpm_by_hand` is on, and until a
    /// speed is measured in the reader otherwise.
    pub cpm: f32,
    /// Use `cpm` instead of the speed measured in the reader.
    pub cpm_by_hand: bool,
    /// Korean books' speed, in Hangul syllables per minute, as `cpm`.
    pub ko_cpm: f32,
    /// Use `ko_cpm` instead of the Korean speed measured in the reader.
    pub ko_cpm_by_hand: bool,
    /// The speeds of the languages after Korean, as `cpm`, by language tag
    /// (`ja`); a language not here reads at its default speed.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub speeds: BTreeMap<String, LangSpeed>,
    /// The window's colours (the reader has its own themes).
    #[serde(default = "Theme::legacy_default")]
    pub theme: Theme,
    /// Size of the interface's text, as a factor of the default
    /// ([`Settings::text_scale`] keeps it in range).
    pub ui_text: f32,
    /// Optional Chinese UI font family for Chinese titles & UI text (`None`: platform default).
    pub chinese_ui_font: Option<String>,
    /// The app's icon, from `assets/icons` (the desktop app's `app_icon` module).
    pub app_icon: AppIcon,
    /// How earned achievements are drawn, from `assets/achievements`.
    pub emblem_style: EmblemStyle,
    /// Local calendar decorations on Home and the floating mascot.
    pub seasonal_effects: bool,
    /// Show the mascot (the app's `mascot` module).
    pub mascot: bool,
    /// Reduce UI motion/animations (replace slide & spring transitions with calm crossfades).
    pub reduce_motion: bool,
    /// Default Chinese segmenter (`"auto"`, `"ltp"`, or `"jieba"`).
    pub default_segmenter: String,
    /// Which mascot design is shown.
    pub mascot_design: MascotDesign,
    /// Switch between all the mascots at random, instead of always showing
    /// [`Settings::mascot_design`] (which then holds the one shown).
    pub mascot_shuffle: bool,
    /// How often: minutes between switches; 0: only when the app starts
    /// ([`SHUFFLE_STEPS`]).
    pub mascot_shuffle_every: u16,
    /// The mascot stays in the reader too, instead of only coming out for the goal.
    pub mascot_in_reader: bool,
    /// When the mascot changes for the night, in minutes after midnight
    /// ([`Settings::night_start`] keeps it in range).
    pub mascot_night: u16,
    /// When the mascot's night ends, in minutes after midnight
    /// ([`Settings::night_end`] keeps it in range).
    pub mascot_night_end: u16,
    /// Where he was dragged to: shares (0 to 1) of the room the window leaves
    /// beside and above him, so that he stays in the window at any size.
    /// `None`: the lower right corner.
    pub mascot_pos: Option<[f32; 2]>,
    /// Integer pixel-art scale multiplier for the mascot (`1..=5`, default `2`).
    pub mascot_scale: u8,
    /// Keyboard shortcuts changed from their defaults, by action, as
    /// `Ctrl+Shift+K` (empty: none). Read by the app's `shortcuts` module.
    pub shortcuts: BTreeMap<String, String>,
    /// Reader keyboard shortcuts changed from their defaults, by action id
    /// (list of key combos like `["ArrowRight", "Space"]`; empty: none).
    pub reader_shortcuts: BTreeMap<String, Vec<String>>,
    /// What reads the text in comics.
    pub comics_ocr: crate::ocr::Choice,
    /// The Comics tab, which is experimental.
    pub comics: bool,
    /// Order of the comics: `hanstat_comics::cards::Sort` by its tag.
    pub comics_sort: String,
    /// The part of the tab shown last: `mine`, `bilibili` or `web`.
    pub comics_section: String,
    /// The user has read what Bilibili's screens in 夜读 are.
    pub comics_bilibili_noted: bool,
    /// Copy added comics into the data folder.
    pub comics_keep_copies: bool,
    /// How the comic reader was left.
    pub comics_reader: ComicsReader,
    /// The Review tab with flashcards, which is experimental.
    pub review: bool,
    /// Where new cards go, by the tag of their language: `yedu`, `anki` or
    /// `both`. Without one the user is asked.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cards_go: BTreeMap<String, String>,
    /// Importing DuChinese stories (the app's `duchinese` module).
    pub duchinese: DuChinese,
    /// LastingTales reading-log integration (compiled only with `--features lastingtales`).
    #[cfg(feature = "lastingtales")]
    pub lastingtales: LastingTales,
    /// Wait for the screen's refresh before showing a frame. Off, a burst of
    /// redraws (a hover animation) runs at thousands of frames a second, which
    /// can make a GPU whine. Read at startup only (the app's `startup` module).
    pub vsync: bool,
    /// Languages the user is actively studying (ordered, deduplicated).
    /// Empty means unfiltered / show all languages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub studied_languages: Vec<Lang>,
    /// Whether the first-run setup wizard has been completed or skipped.
    #[serde(default)]
    pub first_run_completed: bool,
    /// Languages for which this device has already run or dismissed setup
    /// (prevents repeating the New-Language mini-wizard for the same language).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub language_setup_prompted: Vec<Lang>,
    /// Manual book series/volume overrides keyed by book SHA-256 ID (synced with Android).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_series: BTreeMap<String, BookSeriesOverride>,
    /// Per-book Unix ms timestamps when `book_inputs` (options/overrides) were edited.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_inputs_updated: BTreeMap<String, u64>,
    /// Per-book Unix ms timestamps when book titles were manually renamed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_titles_updated: BTreeMap<String, u64>,
    /// What the files of renamed books say. Not synced.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_file_titles: BTreeMap<String, String>,
    /// Authors the user typed, by book (synced with Android).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_authors: BTreeMap<String, BookAuthor>,
}

/// Which books the Library's Books table shows, by how far they are read. The
/// same as Android's `ShelfStatusFilter`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReadFilter {
    #[default]
    All,
    /// Not started.
    Unread,
    /// Started, but neither read to the end nor marked read.
    InProgress,
    /// Read to the end or marked read.
    Read,
}

impl ReadFilter {
    pub fn passes(self, completed: bool, progress: f32) -> bool {
        match self {
            ReadFilter::All => true,
            ReadFilter::Unread => !completed && progress <= 0.0,
            ReadFilter::InProgress => !completed && progress > 0.0,
            ReadFilter::Read => completed,
        }
    }
}

/// Fixed palettes plus two automatic pairs. Keep the legacy Catppuccin
/// "system", "light" and "dark" values readable and writable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    System,
    Light,
    Dark,
    Frappe,
    Macchiato,
    YeduDay,
    YeduNight,
    MatchaLinen,
    ApricotTea,
    #[default]
    YeduSystem,
}

impl Theme {
    // A settings file predating the theme field used the Catppuccin pair.
    fn legacy_default() -> Self {
        Self::System
    }

    pub const ALL: [Self; 10] = [
        Self::YeduDay,
        Self::YeduNight,
        Self::MatchaLinen,
        Self::ApricotTea,
        Self::Light,
        Self::Frappe,
        Self::Macchiato,
        Self::Dark,
        Self::YeduSystem,
        Self::System,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::YeduDay => "Yedu Day",
            Self::YeduNight => "Yedu Night",
            Self::MatchaLinen => "Matcha Linen",
            Self::ApricotTea => "Apricot Tea",
            Self::Light => "Catppuccin Latte",
            Self::Frappe => "Catppuccin Frappé",
            Self::Macchiato => "Catppuccin Macchiato",
            Self::Dark => "Catppuccin Mocha",
            Self::YeduSystem => "System · Yedu",
            Self::System => "System · Catppuccin",
        }
    }

    pub fn resolve(self, system_dark: bool) -> Self {
        match self {
            Self::System if system_dark => Self::Dark,
            Self::System => Self::Light,
            Self::YeduSystem if system_dark => Self::YeduNight,
            Self::YeduSystem => Self::YeduDay,
            fixed => fixed,
        }
    }

    pub fn is_dark(self, system_dark: bool) -> bool {
        !matches!(
            self.resolve(system_dark),
            Self::Light | Self::YeduDay | Self::MatchaLinen | Self::ApricotTea
        )
    }

    pub fn palette_id(self, system_dark: bool) -> &'static str {
        match self.resolve(system_dark) {
            Self::Light => "catppuccin-latte",
            Self::Dark => CatppuccinDark::Mocha.id(),
            Self::Macchiato => CatppuccinDark::Macchiato.id(),
            Self::Frappe => CatppuccinDark::Frappe.id(),
            Self::YeduDay => "yedu-day",
            Self::YeduNight => "yedu-night",
            Self::MatchaLinen => "matcha-linen",
            Self::ApricotTea => "apricot-tea",
            Self::System | Self::YeduSystem => unreachable!(),
        }
    }
}

/// The app's icon: one of the designs in `assets/icons/<folder>`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppIcon {
    /// Built into the executables and packages; the others are set at run time.
    #[default]
    Default,
    Moonrise,
    Echo,
    Rooftop,
    BlossomLake,
}

impl AppIcon {
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Moonrise,
        Self::Echo,
        Self::Rooftop,
        Self::BlossomLake,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Moonrise => "Moonrise",
            Self::Echo => "Echo",
            Self::Rooftop => "Rooftop",
            Self::BlossomLake => "Blossom Lake",
        }
    }

    /// Its folder in `assets/icons`, and its name in `settings.json`.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Moonrise => "moonrise",
            Self::Echo => "echo",
            Self::Rooftop => "rooftop",
            Self::BlossomLake => "blossom-lake",
        }
    }
}

/// The drawings of the achievements. Changing them changes no achievement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EmblemStyle {
    #[default]
    MoonGates,
    StarAtlas,
    NightLibrary,
}

impl EmblemStyle {
    pub const ALL: [Self; 3] = [Self::MoonGates, Self::StarAtlas, Self::NightLibrary];

    pub fn label(self) -> &'static str {
        match self {
            Self::MoonGates => "Moon Gates",
            Self::StarAtlas => "Star Atlas",
            Self::NightLibrary => "Night Library",
        }
    }
}

/// Which mascot is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MascotDesign {
    #[default]
    Design1,
    Design2,
    Design3,
    Design4,
    Design5,
    Design6,
    Design7,
    Design8,
    Design9,
    Design10,
    Design11,
    Design12,
    Design13,
    Design14,
    Design15,
    Design16,
    Design17,
    Design18,
    Design19,
    Design20,
    Design21,
    Design22,
    Design23,
    Design24,
    Design25,
    Design26,
    Design27,
    Design28,
    Design29,
    Design30,
    Design31,
    Design32,
    Design33,
    Design34,
    Design35,
    Design36,
    Design37,
    Design38,
    Design39,
    Design40,
    Design41,
    Design42,
    Design43,
    Design44,
    Design45,
    Design46,
    Design47,
    Design48,
    Design49,
    Design50,
    Design51,
    Design52,
    Design53,
    Design54,
    Design55,
    Design56,
    Design57,
    Design58,
    Design59,
    Design60,
    Design61,
}

impl MascotDesign {
    pub const ALL: [Self; hanstat_reading_core::mascot::DESIGNS as usize] = [
        Self::Design1,
        Self::Design2,
        Self::Design3,
        Self::Design4,
        Self::Design5,
        Self::Design6,
        Self::Design7,
        Self::Design8,
        Self::Design9,
        Self::Design10,
        Self::Design11,
        Self::Design12,
        Self::Design13,
        Self::Design14,
        Self::Design15,
        Self::Design16,
        Self::Design17,
        Self::Design18,
        Self::Design19,
        Self::Design20,
        Self::Design21,
        Self::Design22,
        Self::Design23,
        Self::Design24,
        Self::Design25,
        Self::Design26,
        Self::Design27,
        Self::Design28,
        Self::Design29,
        Self::Design30,
        Self::Design31,
        Self::Design32,
        Self::Design33,
        Self::Design34,
        Self::Design35,
        Self::Design36,
        Self::Design37,
        Self::Design38,
        Self::Design39,
        Self::Design40,
        Self::Design41,
        Self::Design42,
        Self::Design43,
        Self::Design44,
        Self::Design45,
        Self::Design46,
        Self::Design47,
        Self::Design48,
        Self::Design49,
        Self::Design50,
        Self::Design51,
        Self::Design52,
        Self::Design53,
        Self::Design54,
        Self::Design55,
        Self::Design56,
        Self::Design57,
        Self::Design58,
        Self::Design59,
        Self::Design60,
        Self::Design61,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Design1 => "Design 1",
            Self::Design2 => "Design 2",
            Self::Design3 => "Design 3",
            Self::Design4 => "Design 4",
            Self::Design5 => "Design 5",
            Self::Design6 => "Design 6",
            Self::Design7 => "Design 7",
            Self::Design8 => "Design 8",
            Self::Design9 => "Design 9",
            Self::Design10 => "Design 10",
            Self::Design11 => "Design 11",
            Self::Design12 => "Design 12",
            Self::Design13 => "Design 13",
            Self::Design14 => "Design 14",
            Self::Design15 => "Design 15",
            Self::Design16 => "Design 16",
            Self::Design17 => "Design 17",
            Self::Design18 => "Design 18",
            Self::Design19 => "Design 19",
            Self::Design20 => "Design 20",
            Self::Design21 => "Design 21",
            Self::Design22 => "Design 22",
            Self::Design23 => "Design 23",
            Self::Design24 => "Design 24",
            Self::Design25 => "Design 25",
            Self::Design26 => "Design 26",
            Self::Design27 => "Design 27",
            Self::Design28 => "Design 28",
            Self::Design29 => "Design 29",
            Self::Design30 => "Design 30",
            Self::Design31 => "Design 31",
            Self::Design32 => "Design 32",
            Self::Design33 => "Design 33",
            Self::Design34 => "Design 34",
            Self::Design35 => "Design 35",
            Self::Design36 => "Design 36",
            Self::Design37 => "Design 37",
            Self::Design38 => "Design 38",
            Self::Design39 => "Design 39",
            Self::Design40 => "Design 40",
            Self::Design41 => "Design 41",
            Self::Design42 => "Design 42",
            Self::Design43 => "Design 43",
            Self::Design44 => "Design 44",
            Self::Design45 => "Design 45",
            Self::Design46 => "Design 46",
            Self::Design47 => "Design 47",
            Self::Design48 => "Design 48",
            Self::Design49 => "Design 49",
            Self::Design50 => "Design 50",
            Self::Design51 => "Design 51",
            Self::Design52 => "Design 52",
            Self::Design53 => "Design 53",
            Self::Design54 => "Design 54",
            Self::Design55 => "Design 55",
            Self::Design56 => "Design 56",
            Self::Design57 => "Design 57",
            Self::Design58 => "Design 58",
            Self::Design59 => "Design 59",
            Self::Design60 => "Design 60",
            Self::Design61 => "Design 61",
        }
    }

    /// 1-based design number, matching `hanstat_reading_core::mascot`.
    pub const fn number(self) -> u8 {
        self as u8 + 1
    }

    /// Look up a design from its 1-based number.
    pub const fn from_number(n: u8) -> Option<Self> {
        if n >= 1 && (n as usize) <= Self::ALL.len() {
            Some(Self::ALL[(n - 1) as usize])
        } else {
            None
        }
    }

    /// Language group this mascot belongs to.
    pub const fn lang(self) -> hanstat_reading_core::lang::Lang {
        hanstat_reading_core::mascot::design_lang(self.number())
    }

    /// Short display name for this mascot (e.g. `"Flute"`, `"Samurai"`).
    pub fn name(self) -> &'static str {
        hanstat_reading_core::mascot::design_name(self.number())
    }

    /// Iterate over all designs belonging to `lang` in picker order.
    pub fn for_lang(lang: hanstat_reading_core::lang::Lang) -> impl Iterator<Item = &'static Self> {
        hanstat_reading_core::mascot::designs_for_lang(lang).map(|id| &Self::ALL[id as usize - 1])
    }
}

/// How DuChinese stories are imported and kept up to date.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DuChinese {
    /// Enable the DuChinese catalogue, imports, and chapter updates.
    pub enabled: bool,
    /// Where imported books are saved; `None`: `DuChinese books` in the app folder
    /// (`duchinese` there is the cache).
    pub folder: Option<PathBuf>,
    /// New imports in Traditional characters (DuChinese's own `tc_hanzi`).
    pub traditional: bool,
    /// Each paragraph followed by DuChinese's English translation of it.
    pub translations: bool,
    /// Download DuChinese's native narration for each chapter; the reader
    /// plays it synced to the text instead of TTS.
    pub audio: bool,
    /// Check imported stories for new chapters and add them on their own.
    pub auto_update: bool,
    /// Fetch every story's first chapter to show how much of it is known
    /// (asked for, at the user's own risk).
    pub fit_all: bool,
}

impl Default for DuChinese {
    fn default() -> Self {
        DuChinese {
            enabled: false,
            folder: None,
            traditional: false,
            translations: false,
            audio: true,
            auto_update: true,
            fit_all: false,
        }
    }
}

impl DuChinese {
    /// The folder imported books go to.
    pub fn folder(&self) -> PathBuf {
        self.folder
            .clone()
            .unwrap_or_else(|| crate::models::app_dir().join("DuChinese books"))
    }
}

/// When Yedu posts progress updates to LastingTales.
#[cfg(feature = "lastingtales")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LastingTalesPostMode {
    /// Only post when the user explicitly clicks Post progress.
    #[default]
    Manual,
    /// Automatically post once when closing the reader if the chapter changed.
    OnBookClose,
    /// Automatically post when moving to a new chapter.
    OnChapterFinish,
}

/// Settings for the LastingTales reading-log integration.
#[cfg(feature = "lastingtales")]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastingTales {
    pub post_mode: LastingTalesPostMode,
    /// Fetch open journeys once when Yedu starts (never polled on a timer).
    pub fetch_journeys_on_start: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            library_korean: false,
            library_lang: None,
            library_sort: None,
            library_sort_asc: false,
            library_read: None,
            book_inputs: BTreeMap::new(),
            writing_style: false,
            style_weight: crate::style::DEFAULT_WEIGHT,
            skip_hapax: false,
            llm_segmentation: false,
            comics_ocr: crate::ocr::Choice::Automatic,
            comics: false,
            comics_sort: "recent".to_owned(),
            comics_section: "mine".to_owned(),
            comics_bilibili_noted: false,
            comics_keep_copies: false,
            comics_reader: ComicsReader::default(),
            review: false,
            cards_go: BTreeMap::new(),
            cpm: 300.0,
            cpm_by_hand: false,
            ko_cpm: 300.0,
            ko_cpm_by_hand: false,
            speeds: BTreeMap::new(),
            theme: Theme::default(),
            ui_text: 1.0,
            chinese_ui_font: None,
            app_icon: AppIcon::Default,
            emblem_style: EmblemStyle::default(),
            seasonal_effects: true,
            mascot: true,
            reduce_motion: false,
            default_segmenter: "auto".to_owned(),
            mascot_design: MascotDesign::Design1,
            mascot_shuffle: false,
            mascot_shuffle_every: 0,
            mascot_in_reader: false,
            mascot_night: 18 * 60,
            mascot_night_end: 6 * 60,
            mascot_pos: None,
            mascot_scale: 2,
            shortcuts: BTreeMap::new(),
            reader_shortcuts: BTreeMap::new(),
            duchinese: DuChinese::default(),
            #[cfg(feature = "lastingtales")]
            lastingtales: LastingTales::default(),
            vsync: true,
            studied_languages: Vec::new(),
            first_run_completed: false,
            language_setup_prompted: Vec::new(),
            book_series: BTreeMap::new(),
            book_segmenters: BTreeMap::new(),
            book_inputs_updated: BTreeMap::new(),
            book_titles_updated: BTreeMap::new(),
            book_file_titles: BTreeMap::new(),
            book_authors: BTreeMap::new(),
        }
    }
}

/// What [`Settings::ui_text`] may be.
pub const UI_TEXT: std::ops::RangeInclusive<f32> = 0.75..=1.5;

/// Allowed integer pixel-art scales for [`Settings::mascot_scale`].
pub const MASCOT_SCALE_MIN: u8 = hanstat_reading_core::mascot::SCALE_MIN;
pub const MASCOT_SCALE_MAX: u8 = hanstat_reading_core::mascot::SCALE_MAX;

/// The minutes of a day.
pub const DAY_MINUTES: u16 = hanstat_reading_core::mascot::DAY_MINUTES;

/// The places of the mascot shuffle's slider, slowest first: only when the
/// app starts, every 24 to 2 hours by the hour, then every 119 to 1 minutes.
pub const SHUFFLE_STEPS: usize = hanstat_reading_core::mascot::SHUFFLE_STEPS as usize;

/// [`Settings::mascot_shuffle_every`] at a place of the slider (0 to
/// [`SHUFFLE_STEPS`] − 1).
pub fn shuffle_minutes(step: usize) -> u16 {
    hanstat_reading_core::mascot::shuffle_minutes(step as u32) as u16
}

/// The slider's place nearest to `minutes` between switches.
pub fn shuffle_step(minutes: u16) -> usize {
    hanstat_reading_core::mascot::shuffle_step(u32::from(minutes)) as usize
}

impl Settings {
    /// [`Settings::ui_text`], within [`UI_TEXT`].
    pub fn text_scale(&self) -> f32 {
        if self.ui_text.is_finite() {
            self.ui_text.clamp(*UI_TEXT.start(), *UI_TEXT.end())
        } else {
            1.0
        }
    }

    /// [`Settings::mascot_night`], within the day.
    pub fn night_start(&self) -> u16 {
        self.mascot_night.min(DAY_MINUTES - 1)
    }

    /// [`Settings::mascot_night_end`], within the day.
    pub fn night_end(&self) -> u16 {
        self.mascot_night_end.min(DAY_MINUTES - 1)
    }

    /// [`Settings::mascot_scale`], clamped to [`MASCOT_SCALE_MIN`]..=[`MASCOT_SCALE_MAX`].
    pub fn mascot_scale_clamped(&self) -> u8 {
        self.mascot_scale.clamp(MASCOT_SCALE_MIN, MASCOT_SCALE_MAX)
    }

    fn path() -> PathBuf {
        crate::models::app_dir().join("settings.json")
    }

    /// Missing → defaults; unreadable → defaults, the file kept aside
    /// ([`crate::saver::load_json`]).
    pub fn load() -> Self {
        crate::saver::load_json(&Self::path()).unwrap_or_default()
    }

    /// True when this data directory looks like a brand-new install with no
    /// saved `settings.json`, `known.json`, or existing books/history.
    pub fn is_fresh_install() -> bool {
        let dir = crate::models::app_dir();
        if dir.join("settings.json").is_file() || dir.join("known.json").is_file() {
            return false;
        }
        let hist = crate::history::History::path();
        if hist.is_file() {
            return false;
        }
        let books_dir = dir.join("books");
        books_dir
            .read_dir()
            .ok()
            .and_then(|mut it| it.next())
            .is_none()
    }

    /// Whether adding a book in `lang` should pop up the New-Language mini-wizard.
    pub fn needs_language_setup(&self, lang: Lang) -> bool {
        self.first_run_completed
            && !self.studied_languages.contains(&lang)
            && !self.language_setup_prompted.contains(&lang)
    }

    /// Add `lang` to `studied_languages` (and `language_setup_prompted`) if not present.
    pub fn add_studied_language(&mut self, lang: Lang) -> bool {
        let mut changed = false;
        if !self.studied_languages.contains(&lang) {
            self.studied_languages.push(lang);
            changed = true;
        }
        if !self.language_setup_prompted.contains(&lang) {
            self.language_setup_prompted.push(lang);
            changed = true;
        }
        changed
    }

    /// Mark `langs` as prompted on this device so the New-Language mini-wizard
    /// does not repeat for them.
    pub fn mark_languages_prompted(&mut self, langs: impl IntoIterator<Item = Lang>) -> bool {
        let mut changed = false;
        for lang in langs {
            if !self.language_setup_prompted.contains(&lang) {
                self.language_setup_prompted.push(lang);
                changed = true;
            }
        }
        changed
    }

    /// Languages visible in the UI: `studied_languages` unioned with `extra_existing`
    /// (languages that already have concrete data in the given scope, e.g. imported books,
    /// decks, configured Anki profiles, or installed models). Falls back to `Lang::ALL`
    /// only when both `studied_languages` and `extra_existing` are empty.
    pub fn visible_languages(&self, extra_existing: &[Lang]) -> Vec<Lang> {
        let mut out = Vec::new();
        for &l in &self.studied_languages {
            if !out.contains(&l) {
                out.push(l);
            }
        }
        for &l in extra_existing {
            if !out.contains(&l) {
                out.push(l);
            }
        }
        if out.is_empty() {
            Lang::ALL.to_vec()
        } else {
            out
        }
    }

    /// Default language to select initially or when clamping a removed language.
    pub fn default_visible_language(&self, extra_existing: &[Lang]) -> Lang {
        self.visible_languages(extra_existing)
            .first()
            .copied()
            .unwrap_or(Lang::Zh)
    }

    /// Whether `lang` is visible in the UI (studied or present in `extra_existing`,
    /// or all languages when both are empty).
    pub fn is_lang_visible(&self, lang: Lang, extra_existing: &[Lang]) -> bool {
        self.visible_languages(extra_existing).contains(&lang)
    }

    /// Auto-seed `studied_languages` (and `language_setup_prompted`) from existing
    /// library book languages for older profiles that have never set `studied_languages`.
    /// Returns `true` if `studied_languages` changed.
    pub fn seed_studied_languages_from_library(
        &mut self,
        library_langs: &[Lang],
        studied_sync_ts: u64,
    ) -> bool {
        if !self.studied_languages.is_empty() || studied_sync_ts > 0 || library_langs.is_empty() {
            return false;
        }
        let mut changed = false;
        for &l in library_langs {
            changed |= self.add_studied_language(l);
        }
        changed
    }

    /// Partition `Lang::ALL` into `(active, other)` where `active` contains
    /// `studied_languages` unioned with `extra_active` (e.g. languages that have
    /// books in the Library). When empty or all are active, `other` is empty.
    pub fn partition_languages(&self, extra_active: &[Lang]) -> (Vec<Lang>, Vec<Lang>) {
        if self.studied_languages.is_empty() && extra_active.is_empty() {
            return (Lang::ALL.to_vec(), Vec::new());
        }
        let mut active = Vec::new();
        for &l in &self.studied_languages {
            if !active.contains(&l) {
                active.push(l);
            }
        }
        for &l in extra_active {
            if !active.contains(&l) {
                active.push(l);
            }
        }
        let other: Vec<Lang> = Lang::ALL
            .into_iter()
            .filter(|l| !active.contains(l))
            .collect();
        if active.is_empty() || other.is_empty() {
            (Lang::ALL.to_vec(), Vec::new())
        } else {
            (active, other)
        }
    }

    /// Canonical BCP-47 tags for syncing `studied_languages`.
    pub fn studied_language_tags(&self) -> Vec<String> {
        self.studied_languages
            .iter()
            .map(|l| l.tag().to_owned())
            .collect()
    }

    /// Parse synced BCP-47 tags into a deduplicated `Vec<Lang>`.
    pub fn parse_studied_language_tags(tags: &[String]) -> Vec<Lang> {
        let mut out = Vec::new();
        for t in tags {
            if let Some(l) = Lang::from_code(t)
                && !out.contains(&l)
            {
                out.push(l);
            }
        }
        out
    }

    pub fn inputs_for(&self, path: &Path, id: Option<&str>) -> InputOptions {
        if self.book_inputs.is_empty() {
            return InputOptions::default();
        }
        let owned;
        let id = match id {
            Some(id) => id,
            None => {
                owned = crate::history::file_id(path).ok();
                owned.as_deref().unwrap_or_default()
            }
        };
        self.book_inputs.get(id).copied().unwrap_or_default()
    }

    pub fn set_inputs_for(&mut self, id: &str, options: InputOptions) {
        if options == InputOptions::default() {
            self.book_inputs.remove(id);
        } else {
            self.book_inputs.insert(id.to_owned(), options);
        }
    }

    /// Effective reading speed in chars/syllables/words per minute of `lang` books:
    /// uses the user's manual override when enabled, else prefers `measured` (from reader sessions).
    pub fn effective_cpm_of(&self, lang: Lang, measured: Option<f64>) -> f64 {
        let LangSpeed {
            cpm: manual,
            by_hand,
        } = self.speed(lang);
        if by_hand {
            manual.max(40.0) as f64
        } else {
            measured
                .filter(|v| v.is_finite() && *v >= 40.0)
                .unwrap_or_else(|| manual.max(40.0) as f64)
        }
    }

    /// The language the Library shows.
    pub fn library_lang(&self) -> Lang {
        self.library_lang.unwrap_or_else(|| {
            if self.library_korean {
                Lang::Ko
            } else {
                self.studied_languages.first().copied().unwrap_or(Lang::Zh)
            }
        })
    }

    pub fn set_library_lang(&mut self, lang: Lang) {
        self.library_korean = lang.is_ko();
        self.library_lang = Some(lang);
    }

    /// `lang`'s speed as set: by hand or not, and its characters a minute.
    pub fn speed(&self, lang: Lang) -> LangSpeed {
        match lang {
            Lang::Zh => LangSpeed {
                cpm: self.cpm,
                by_hand: self.cpm_by_hand,
            },
            Lang::Ko => LangSpeed {
                cpm: self.ko_cpm,
                by_hand: self.ko_cpm_by_hand,
            },
            _ => self.speeds.get(lang.tag()).copied().unwrap_or(LangSpeed {
                cpm: lang.spec().default_speed,
                by_hand: false,
            }),
        }
    }

    pub fn set_speed(&mut self, lang: Lang, speed: LangSpeed) {
        match lang {
            Lang::Zh => (self.cpm, self.cpm_by_hand) = (speed.cpm, speed.by_hand),
            Lang::Ko => (self.ko_cpm, self.ko_cpm_by_hand) = (speed.cpm, speed.by_hand),
            _ => {
                self.speeds.insert(lang.tag().to_owned(), speed);
            }
        }
    }

    /// Parse [`Settings::default_segmenter`] into a [`crate::segment::SegmenterKind`].
    pub fn segmenter_kind(&self) -> crate::segment::SegmenterKind {
        match self.default_segmenter.to_ascii_lowercase().as_str() {
            "ltp" => crate::segment::SegmenterKind::Ltp,
            "jieba" => crate::segment::SegmenterKind::Jieba,
            _ => crate::segment::SegmenterKind::Auto,
        }
    }

    pub fn set_segmenter_kind(&mut self, kind: crate::segment::SegmenterKind) {
        self.default_segmenter = match kind {
            crate::segment::SegmenterKind::Auto
            | crate::segment::SegmenterKind::Kiwi
            | crate::segment::SegmenterKind::Sudachi
            | crate::segment::SegmenterKind::European => "auto",
            crate::segment::SegmenterKind::Ltp => "ltp",
            crate::segment::SegmenterKind::Jieba => "jieba",
        }
        .to_owned();
    }

    pub fn book_segmenter_override(&self, id: &str) -> Option<crate::segment::SegmenterKind> {
        match self.book_segmenters.get(id)?.to_ascii_lowercase().as_str() {
            "ltp" => Some(crate::segment::SegmenterKind::Ltp),
            "jieba" => Some(crate::segment::SegmenterKind::Jieba),
            _ => None,
        }
    }

    pub fn segmenter_for(
        &self,
        id: &str,
        default: crate::segment::SegmenterKind,
    ) -> crate::segment::SegmenterKind {
        self.book_segmenter_override(id).unwrap_or(default)
    }

    pub fn set_segmenter_for(&mut self, id: &str, seg: Option<crate::segment::SegmenterKind>) {
        match seg {
            Some(crate::segment::SegmenterKind::Ltp) => {
                self.book_segmenters.insert(id.to_owned(), "ltp".to_owned());
            }
            Some(crate::segment::SegmenterKind::Jieba) => {
                self.book_segmenters
                    .insert(id.to_owned(), "jieba".to_owned());
            }
            _ => {
                self.book_segmenters.remove(id);
            }
        }
    }

    pub fn save(&self) -> Result<(), String> {
        crate::saver::write(&Self::path(), serde_json::to_vec_pretty(self).unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_icon_names_its_folder_and_defaults() {
        assert_eq!(Settings::default().app_icon, AppIcon::Default);
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.app_icon, AppIcon::Default);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons");
        for icon in AppIcon::ALL {
            let json = serde_json::to_string(&icon).unwrap();
            assert_eq!(json, format!("\"{}\"", icon.folder()));
            assert_eq!(serde_json::from_str::<AppIcon>(&json).unwrap(), icon);
            let dir = root.join(icon.folder());
            for file in ["icon.ico", "icon.png", "hanstat.icns"] {
                assert!(dir.join(file).is_file(), "{}", dir.join(file).display());
            }
            let res = format!("yedu_{}", icon.folder().replace('-', "_"));
            let adaptive = dir.join(format!("android/res/mipmap-anydpi-v26/{res}.xml"));
            assert!(adaptive.is_file(), "{}", adaptive.display());
        }
    }

    #[test]
    fn duchinese_requires_opt_in_even_with_existing_preferences() {
        assert!(!Settings::default().duchinese.enabled);
        let mut old: Settings =
            serde_json::from_str(r#"{"duchinese":{"auto_update":true,"fit_all":true}}"#).unwrap();
        assert!(!old.duchinese.enabled);
        assert!(old.duchinese.auto_update && old.duchinese.fit_all);
        old.duchinese.enabled = true;
        let json = serde_json::to_string(&old).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), old);
    }

    #[test]
    fn app_theme_choices_and_fixed_system_pairs() {
        for theme in Theme::ALL {
            let s = Settings {
                theme,
                ..Settings::default()
            };
            let saved = serde_json::to_string(&s).unwrap();
            assert_eq!(
                serde_json::from_str::<Settings>(&saved).unwrap().theme,
                theme
            );
            for dark in [false, true] {
                let id = theme.palette_id(dark);
                let r = hanstat_reading_core::theme::reader_theme_by_id_opt(id).unwrap();
                assert_eq!(theme.is_dark(dark), r.dark);
                if !matches!(theme, Theme::System | Theme::YeduSystem) {
                    assert_eq!(theme.resolve(dark), theme);
                }
            }
        }
        assert_eq!(Theme::System.resolve(false), Theme::Light);
        assert_eq!(Theme::System.resolve(true), Theme::Dark);
        assert_eq!(Theme::YeduSystem.resolve(false), Theme::YeduDay);
        assert_eq!(Theme::YeduSystem.resolve(true), Theme::YeduNight);
    }

    #[test]
    fn theme_and_night_default_and_are_kept() {
        assert_eq!(Settings::default().theme, Theme::YeduSystem);
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(
            (
                old.theme,
                old.mascot_design,
                old.night_start(),
                old.night_end()
            ),
            (Theme::System, MascotDesign::Design1, 18 * 60, 6 * 60)
        );
        let s = Settings {
            theme: Theme::Light,
            mascot_design: MascotDesign::Design2,
            mascot_night: 21 * 60 + 30,
            mascot_night_end: 7 * 60 + 15,
            ..Settings::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""theme":"light""#), "{json}");
        assert!(json.contains(r#""mascot_design":"design2""#), "{json}");
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
        let s: Settings =
            serde_json::from_str(r#"{"mascot_night": 5000, "mascot_night_end": 9999}"#).unwrap();
        assert_eq!((s.night_start(), s.night_end()), (1439, 1439));
    }

    #[test]
    fn shuffle_slider_goes_from_startup_by_hours_then_minutes() {
        let all: Vec<u16> = (0..SHUFFLE_STEPS).map(shuffle_minutes).collect();
        assert_eq!(&all[..3], &[0, 24 * 60, 23 * 60]);
        assert_eq!(&all[22..26], &[3 * 60, 2 * 60, 119, 118]);
        assert_eq!(all.last(), Some(&1));
        assert!(all.windows(2).skip(1).all(|w| w[0] > w[1]));
        for (step, &m) in all.iter().enumerate() {
            assert_eq!(shuffle_step(m), step);
        }
        // Hand-edited values go to the nearest place.
        assert_eq!(shuffle_minutes(shuffle_step(140)), 120);
        assert_eq!(shuffle_minutes(shuffle_step(5000)), 24 * 60);
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!((old.mascot_shuffle, old.mascot_shuffle_every), (false, 0));
    }

    #[test]
    fn text_scale_defaults_and_stays_in_range() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.text_scale(), 1.0);
        for (set, got) in [(1.2, 1.2), (9.0, 1.5), (0.0, 0.75), (f32::NAN, 1.0)] {
            let s = Settings {
                ui_text: set,
                ..Settings::default()
            };
            assert_eq!(s.text_scale(), got);
        }
    }

    #[test]
    fn library_view_state_defaults_and_round_trips() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.library_sort, None);
        assert!(!old.library_sort_asc);
        assert_eq!(old.library_read, None);
        let json = serde_json::to_string(&old).unwrap();
        assert!(
            !json.contains("library_sort\":") && !json.contains("library_read"),
            "{json}"
        );
        let s = Settings {
            library_sort: Some("Field:3".into()),
            library_sort_asc: true,
            library_read: Some(ReadFilter::Unread),
            ..Settings::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""library_read":"unread""#), "{json}");
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
    }

    #[test]
    fn read_filter_passes() {
        use ReadFilter::*;
        let shown =
            |completed, progress| [Unread, InProgress, Read].map(|f| f.passes(completed, progress));
        // Each book is in one of the three.
        assert_eq!(shown(false, 0.0), [true, false, false]);
        assert_eq!(shown(false, 0.004), [false, true, false]);
        assert_eq!(shown(false, 0.99), [false, true, false]);
        assert_eq!(shown(true, 1.0), [false, false, true]);
        // Marked read without being opened here.
        assert_eq!(shown(true, 0.0), [false, false, true]);
        assert!(All.passes(true, 1.0) && All.passes(false, 0.0));
    }

    #[test]
    fn seasonal_effects_default_on_and_round_trip() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.seasonal_effects);
        settings.seasonal_effects = false;
        let saved = serde_json::to_string(&settings).unwrap();
        assert!(
            !serde_json::from_str::<Settings>(&saved)
                .unwrap()
                .seasonal_effects
        );
    }

    #[test]
    fn vsync_defaults_on_and_round_trips() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(old.vsync);
        let s = Settings {
            vsync: false,
            ..Settings::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""vsync":false"#), "{json}");
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
    }

    #[test]
    fn llm_segmentation_defaults_off_and_round_trips() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(!old.llm_segmentation);
        let s = Settings {
            llm_segmentation: true,
            ..Settings::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""llm_segmentation":true"#), "{json}");
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
    }

    /// Chinese and Korean speeds stay in their old fields; later languages
    /// go by tag and read at their default speed until set.
    #[test]
    fn speeds_by_language() {
        use hanstat_reading_core::lang::Lang;
        let mut s = Settings::default();
        assert_eq!(s.speed(Lang::Ja).cpm, Lang::Ja.spec().default_speed);
        s.set_speed(
            Lang::Ko,
            LangSpeed {
                cpm: 150.0,
                by_hand: true,
            },
        );
        s.set_speed(
            Lang::Ja,
            LangSpeed {
                cpm: 420.0,
                by_hand: true,
            },
        );
        assert_eq!((s.ko_cpm, s.ko_cpm_by_hand), (150.0, true));
        assert_eq!(s.effective_cpm_of(Lang::Ja, Some(900.0)), 420.0);
        assert_eq!(s.effective_cpm_of(Lang::Zh, Some(900.0)), 900.0);
        let json = serde_json::to_string(&s).unwrap();
        assert!(
            json.contains(r#""speeds":{"ja":{"cpm":420.0,"by_hand":true}}"#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
        // Without later languages nothing new is written.
        assert!(
            !serde_json::to_string(&Settings::default())
                .unwrap()
                .contains("speeds")
        );
    }

    #[test]
    fn studied_languages_and_new_language_prompt_tracking() {
        use hanstat_reading_core::lang::Lang;
        let mut s = Settings::default();
        assert!(!s.first_run_completed);
        assert!(!s.needs_language_setup(Lang::Ja));

        s.first_run_completed = true;
        s.add_studied_language(Lang::Zh);
        assert!(!s.needs_language_setup(Lang::Zh));
        assert!(s.needs_language_setup(Lang::Ja));

        let (active, other) = s.partition_languages(&[Lang::Ko]);
        assert_eq!(active, vec![Lang::Zh, Lang::Ko]);
        assert_eq!(other.len(), Lang::COUNT - 2);
        assert!(!other.contains(&Lang::Zh));
        assert!(!other.contains(&Lang::Ko));

        // Dismissing setup for Japanese prevents future nags without adding it to studied_languages.
        s.mark_languages_prompted([Lang::Ja]);
        assert!(!s.needs_language_setup(Lang::Ja));
        assert!(!s.studied_languages.contains(&Lang::Ja));

        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn visible_languages_and_legacy_library_seeding() {
        use hanstat_reading_core::lang::Lang;

        // Fresh empty settings fall back to Lang::ALL when no extra languages exist.
        let mut s = Settings::default();
        assert_eq!(s.visible_languages(&[]), Lang::ALL.to_vec());
        assert_eq!(s.default_visible_language(&[]), Lang::Zh);

        // Legacy profile with existing library books and unset sync timestamp seeds studied_languages.
        assert!(s.seed_studied_languages_from_library(&[Lang::Ja, Lang::De], 0));
        assert_eq!(s.studied_languages, vec![Lang::Ja, Lang::De]);
        assert!(s.language_setup_prompted.contains(&Lang::Ja));
        assert!(s.language_setup_prompted.contains(&Lang::De));
        assert_eq!(s.visible_languages(&[]), vec![Lang::Ja, Lang::De]);
        assert_eq!(s.default_visible_language(&[]), Lang::Ja);
        assert_eq!(s.library_lang(), Lang::Ja);
        assert!(s.is_lang_visible(Lang::Ja, &[]));
        assert!(!s.is_lang_visible(Lang::Zh, &[]));
        // Existing extra language is included without leaking unrelated languages.
        assert_eq!(
            s.visible_languages(&[Lang::Ko]),
            vec![Lang::Ja, Lang::De, Lang::Ko]
        );

        // Re-running migration is a no-op once studied_languages is non-empty.
        assert!(!s.seed_studied_languages_from_library(&[Lang::Zh], 0));
        assert_eq!(s.studied_languages, vec![Lang::Ja, Lang::De]);

        // Explicitly cleared studied_languages with a non-zero sync timestamp is NOT overwritten.
        let mut cleared = Settings::default();
        assert!(!cleared.seed_studied_languages_from_library(&[Lang::Zh], 1_700_000_000_000));
        assert!(cleared.studied_languages.is_empty());
    }
}
